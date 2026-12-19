//! Shapes a plain value after a template document, node by node.

use std::collections::HashMap;

use crate::error::Result;
use crate::shape;
use crate::types::{Document, Flag, Node, Typed, Val, Version, WireType};
use crate::value::Value;

/// A template node: its type, flag and payload.
type Hint<'a> = (WireType, Option<Flag>, &'a Val);

impl Document {
    /// `value` with the wire shape of `template` where paths line up: members by name, items by
    /// index (extra items borrow the last item's shape). Anything else gets the saver's layout.
    /// Fails only when `value` nests deeper than `MAX_DEPTH`.
    pub fn from_value_like(value: &Value, template: &Document) -> Result<Document> {
        shape::check_depth(value, 0)?;
        let version = template.header.version;
        let hint = (template.root.ty, template.root.flag, &template.root.value);
        let root = node_like(value, Some(hint), version)?;
        Ok(Document { header: template.header, strings: template.strings.clone(), root })
    }
}

fn node_like(v: &Value, hint: Option<Hint<'_>>, version: Version) -> Result<Node> {
    if let Some((ty, flag, hval)) = hint {
        if let Some((ty, value)) = shape_as(v, ty, hval, version)? {
            // A flag only survives on the type it was found on.
            let flag = flag.filter(|f| f.allowed_on(ty));
            return Ok(Node { ty, flag, value });
        }
    }
    Node::from_value(v, version)
}

fn shape_as(v: &Value, ty: WireType, hval: &Val, version: Version) -> Result<Option<(WireType, Val)>> {
    Ok(match (v, hval) {
        (Value::Array(items), Val::Array(h)) if !h.is_empty() || items.is_empty() => {
            let nodes = items
                .iter()
                .enumerate()
                .map(|(i, it)| node_like(it, h.get(i).or(h.last()).map(|n| (n.ty, n.flag, &n.value)), version))
                .collect::<Result<_>>()?;
            Some((WireType::Array, Val::Array(nodes)))
        }
        (Value::Array(items), Val::Typed(t)) if !items.is_empty() => match typed_items(items, t, version)? {
            Some((elem, items)) => {
                let ty = if items.len() > 255 { WireType::ArrayTyped } else { ty };
                Some((ty, Val::Typed(Typed { elem, flag: t.flag, items })))
            }
            None => None,
        },
        (Value::Object(members), Val::Object(h)) => {
            // Members with the same name pair up in order.
            let mut by_name: HashMap<&str, Vec<&Node>> = HashMap::new();
            for (k, n) in h {
                by_name.entry(k).or_default().push(n);
            }
            let mut seen: HashMap<&str, usize> = HashMap::new();
            let mut nodes = Vec::with_capacity(members.len());
            for (k, mv) in members {
                let nth = seen.entry(k).or_default();
                let hint = by_name.get(k.as_str()).and_then(|list| list.get(*nth)).map(|n| (n.ty, n.flag, &n.value));
                *nth += 1;
                nodes.push((k.clone(), node_like(mv, hint, version)?));
            }
            Some((WireType::Object, Val::Object(nodes)))
        }
        (Value::Array(_) | Value::Object(_), _) => None,
        _ => scalar(v, ty, version),
    })
}

/// Items under the template's shared element type; numbers widen until all fit.
fn typed_items(items: &[Value], t: &Typed, version: Version) -> Result<Option<(WireType, Vec<Val>)>> {
    let container = matches!(t.elem, WireType::Object | WireType::Array) || t.elem.is_typed_array();
    if container {
        let mut out = Vec::with_capacity(items.len());
        for (i, it) in items.iter().enumerate() {
            let Some(h) = t.items.get(i).or(t.items.last()) else { return Ok(None) };
            match shape_as(it, t.elem, h, version)? {
                Some((ty, val)) if ty == t.elem => out.push(val),
                _ => return Ok(None),
            }
        }
        return Ok(Some((t.elem, out)));
    }
    let mut elem = t.elem;
    loop {
        if let Some(vals) = items.iter().map(|it| exact(it, elem)).collect::<Option<Vec<_>>>() {
            return Ok(Some((elem, vals)));
        }
        let Some(next) = widen(elem) else { return Ok(None) };
        elem = next;
    }
}

fn widen(ty: WireType) -> Option<WireType> {
    use WireType as T;
    Some(match ty {
        T::Int8 | T::Int16 | T::Int64Zero | T::Int64One => T::Int32,
        T::Int32 => T::Int64,
        T::UInt8 | T::UInt16 | T::UInt32Zero | T::UInt32One => T::UInt32,
        T::UInt32 => T::UInt64,
        T::Float | T::DoubleZero | T::DoubleOne => T::Double,
        T::True | T::False => T::Bool,
        _ => return None,
    })
}

/// A lone scalar under the template type: constant codes are re-chosen as the saver would.
fn scalar(v: &Value, ty: WireType, version: Version) -> Option<(WireType, Val)> {
    use WireType as T;
    let chosen = match (v, ty) {
        (Value::Bool(b), T::True | T::False) => Some(if *b { T::True } else { T::False }),
        (Value::Int(i), T::Int64Zero | T::Int64One) => Some(shape::int(*i)),
        (Value::UInt(u), T::Int64Zero | T::Int64One) => i64::try_from(*u).ok().map(shape::int),
        (Value::UInt(u), T::UInt32Zero | T::UInt32One) => Some(shape::uint(*u, version)),
        (Value::Int(i), T::UInt32Zero | T::UInt32One) => u64::try_from(*i).ok().map(|u| shape::uint(u, version)),
        (Value::Double(d), T::DoubleZero | T::DoubleOne) => Some(shape::double(*d)),
        _ => None,
    };
    if let Some(t) = chosen {
        return Some((t, exact(v, t)?));
    }
    let mut t = ty;
    loop {
        if let Some(val) = exact(v, t) {
            return Some((t, val));
        }
        t = widen(t)?;
    }
}

/// An integer as a float of the given width, only when the float holds it exactly.
fn int_as_f64(i: i128) -> Option<f64> {
    let d = i as f64;
    (d.abs() < 1.0e30 && d as i128 == i).then_some(d)
}

fn int_as_f32(i: i128) -> Option<f32> {
    let d = i as f32;
    (d.abs() < 1.0e30 && d as i128 == i).then_some(d)
}

/// `v` stored under exactly `ty`. Integers may land in a float type only exactly; floats never truncate.
fn exact(v: &Value, ty: WireType) -> Option<Val> {
    use WireType as T;
    let int = match v {
        Value::Int(i) => Some(i128::from(*i)),
        Value::UInt(u) => Some(i128::from(*u)),
        _ => None,
    };
    let signed = |lo: i64, hi: i64| int.and_then(|i| i64::try_from(i).ok()).filter(|i| (lo..=hi).contains(i)).map(Val::Int);
    let unsigned = |hi: u64| int.and_then(|i| u64::try_from(i).ok()).filter(|u| *u <= hi).map(Val::UInt);
    match (ty, v) {
        (T::Null, Value::Null) | (T::True, Value::Bool(true)) | (T::False, Value::Bool(false)) => Some(Val::None),
        (T::Bool, Value::Bool(b)) => Some(Val::Bool(u8::from(*b))),
        (T::Int64Zero | T::UInt32Zero, _) if int == Some(0) => Some(Val::None),
        (T::Int64One | T::UInt32One, _) if int == Some(1) => Some(Val::None),
        (T::DoubleZero, Value::Double(d)) if *d == 0.0 => Some(Val::None),
        (T::DoubleOne, Value::Double(d)) if *d == 1.0 => Some(Val::None),
        (T::Int8, _) => signed(i8::MIN.into(), i8::MAX.into()),
        (T::Int16, _) => signed(i16::MIN.into(), i16::MAX.into()),
        (T::Int32, _) => signed(i32::MIN.into(), i32::MAX.into()),
        (T::Int64, _) => signed(i64::MIN, i64::MAX),
        (T::UInt8, _) => unsigned(u8::MAX.into()),
        (T::UInt16, _) => unsigned(u16::MAX.into()),
        (T::UInt32, _) => unsigned(u32::MAX.into()),
        (T::UInt64, _) => unsigned(u64::MAX),
        // A double that overflows a float stays out; NaN and infinity pass as they are.
        (T::Float, Value::Double(d)) => Some(*d as f32).filter(|f| f.is_finite() == d.is_finite()).map(Val::Float),
        (T::Float, _) => int_as_f32(int?).map(Val::Float),
        (T::Double, Value::Double(d)) => Some(Val::Double(*d)),
        (T::Double, _) => int_as_f64(int?).map(Val::Double),
        (T::String, Value::String(s)) => Some(Val::String(s.clone())),
        (T::Blob, Value::Blob(b)) => Some(Val::Blob(b.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Compression, Guid, Header};

    fn template() -> Document {
        let header = Header { version: Version::V4, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let op = |v: f32| Node::new(WireType::Object, Val::Object(vec![("m_flRadius".into(), Node::new(WireType::Float, Val::Float(v)))]));
        let root = Node::new(
            WireType::Object,
            Val::Object(vec![
                ("m_nCount".into(), Node::new(WireType::Int16, Val::Int(3))),
                ("m_bOn".into(), Node::new(WireType::False, Val::None)),
                (
                    "m_Ops".into(),
                    Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![op(1.5).value] })),
                ),
                ("m_Name".into(), Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String("a.vmat".into()) }),
            ]),
        );
        Document { header, strings: vec!["m_nCount".to_string()].into(), root }
    }

    #[test]
    fn template_round_trip_is_identity() {
        let t = template();
        assert_eq!(Document::from_value_like(&t.to_value(), &t).unwrap(), t);
    }

    #[test]
    fn edited_values_keep_the_template_shape() {
        let t = template();
        let op = |r: f64| Value::Object(vec![("m_flRadius".into(), Value::Double(r))]);
        let v = Value::Object(vec![
            ("m_nCount".into(), Value::Int(40000)),
            ("m_bOn".into(), Value::Bool(true)),
            ("m_Ops".into(), Value::Array(vec![op(2.0), op(3.0)])),
            ("m_Name".into(), Value::String("b.vmat".into())),
            ("m_New".into(), Value::UInt(1)),
        ]);
        let d = Document::from_value_like(&v, &t).unwrap();
        let Val::Object(m) = &d.root.value else { panic!() };
        assert_eq!((m[0].1.ty, &m[0].1.value), (WireType::Int32, &Val::Int(40000)));
        assert_eq!(m[1].1.ty, WireType::True);
        let Val::Typed(ops) = &m[2].1.value else { panic!() };
        assert_eq!((m[2].1.ty, ops.items.len()), (WireType::ArrayTypedByteLength, 2));
        assert_eq!(ops.items[1], Val::Object(vec![("m_flRadius".into(), Node::new(WireType::Float, Val::Float(3.0)))]));
        assert_eq!(m[3].1.flag, Some(Flag::Resource));
        // v4 template: no unsigned constants.
        assert_eq!(m[4].1.ty, WireType::UInt32);
        assert_eq!(d.to_value(), v);
    }

    fn like(v: &Value, t: &Document) -> Document {
        Document::from_value_like(v, t).unwrap()
    }

    fn doc(root: Node, version: Version) -> Document {
        let header = Header { version, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        Document { header, strings: Default::default(), root }
    }

    fn obj(members: Vec<(&str, Node)>) -> Node {
        Node::new(WireType::Object, Val::Object(members.into_iter().map(|(k, n)| (k.to_owned(), n)).collect()))
    }

    fn typed(ty: WireType, elem: WireType, items: Vec<Val>) -> Node {
        Node::new(ty, Val::Typed(Typed { elem, flag: None, items }))
    }

    #[test]
    fn a_value_nested_too_deep_is_an_error() {
        let t = template();
        let nest = |n: usize| (0..n).fold(Value::Int(1), |v, _| Value::Array(vec![v]));
        assert!(Document::from_value_like(&nest(crate::MAX_DEPTH), &t).is_ok());
        assert!(matches!(Document::from_value_like(&nest(crate::MAX_DEPTH + 1), &t), Err(crate::Error::TooDeep(_))));
        let deep = nest(200_000);
        assert!(Document::from_value_like(&deep, &t).is_err());
        std::mem::forget(deep);
    }

    #[test]
    fn duplicate_member_names_pair_up_in_order() {
        let root = obj(vec![("a", Node::new(WireType::Int16, Val::Int(1))), ("a", Node::new(WireType::UInt8, Val::UInt(2)))]);
        let t = doc(root, Version::V5);
        assert_eq!(like(&t.to_value(), &t), t);
    }

    #[test]
    fn numbers_widen_but_never_lose_anything() {
        let t = doc(
            obj(vec![
                ("f", Node::new(WireType::Float, Val::Float(0.5))),
                ("i", Node::new(WireType::Int32, Val::Int(7))),
                ("arr", typed(WireType::ArrayTypedAux, WireType::Float, vec![Val::Float(0.5)])),
                ("ints", typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(7)])),
            ]),
            Version::V5,
        );
        let v = Value::Object(vec![
            ("f".into(), Value::Double(1e300)),
            ("i".into(), Value::Double(0.5)),
            ("arr".into(), Value::Array(vec![Value::Double(0.25), Value::Double(1e300)])),
            ("ints".into(), Value::Array(vec![Value::Int(1), Value::Int(1 << 40)])),
        ]);
        let d = like(&v, &t);
        assert_eq!(d.to_value(), v);
        let Val::Object(m) = &d.root.value else { panic!() };
        assert_eq!(m[0].1.ty, WireType::Double);
        assert_eq!(m[1].1.ty, WireType::Double);
        assert!(matches!(&m[2].1.value, Val::Typed(Typed { elem: WireType::Double, .. })));
        assert!(matches!(&m[3].1.value, Val::Typed(Typed { elem: WireType::Int64, .. })));
        assert_eq!(crate::decode(&d.encode().unwrap()).unwrap().to_value(), v);
        // An integer a float cannot hold exactly does not round silently.
        let big = Value::Object(vec![("f".into(), Value::Int((1 << 24) + 1))]);
        let widened = like(&big, &t);
        assert_eq!(widened.to_value(), Value::Object(vec![("f".into(), Value::Double(16_777_217.0))]));
        let Val::Object(m) = &widened.root.value else { panic!() };
        assert_eq!(m[0].1.ty, WireType::Double);
    }

    #[test]
    fn emptied_and_grown_arrays_stay_encodable() {
        let t = doc(
            obj(vec![
                ("a", typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)])),
                ("g", typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)])),
            ]),
            Version::V5,
        );
        let v = Value::Object(vec![("a".into(), Value::Array(vec![])), ("g".into(), Value::Array((0..300).map(Value::Int).collect()))]);
        let d = like(&v, &t);
        let Val::Object(m) = &d.root.value else { panic!() };
        assert_eq!(m[0].1.ty, WireType::Array);
        assert_eq!(m[1].1.ty, WireType::ArrayTyped);
        assert_eq!(crate::decode(&d.encode().unwrap()).unwrap().to_value(), v);
    }

    #[test]
    fn nested_typed_arrays_with_an_empty_member_fall_back_to_plain() {
        let inner = |items: Vec<Val>| Val::Typed(Typed { elem: WireType::Int32, flag: None, items });
        let t = doc(obj(vec![("g", typed(WireType::ArrayTypedByteLength, WireType::ArrayTypedByteLength, vec![inner(vec![Val::Int(1)])]))]), Version::V4);
        let v = Value::Object(vec![("g".into(), Value::Array(vec![Value::Array(vec![Value::Int(1)]), Value::Array(vec![])]))]);
        let d = like(&v, &t);
        assert_eq!(crate::decode(&d.encode().unwrap()).unwrap().to_value(), v);
    }

    #[test]
    fn flags_follow_the_type_they_sit_on() {
        let t = doc(obj(vec![("m", Node { ty: WireType::String, flag: Some(Flag::Resource), value: Val::String("a".into()) })]), Version::V5);
        let v = Value::Object(vec![("m".into(), Value::Int(3))]);
        let Val::Object(m) = like(&v, &t).root.value else { panic!() };
        assert_eq!((m[0].1.ty, m[0].1.flag), (WireType::Int32, None));
    }
}
