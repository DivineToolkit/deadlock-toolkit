//! Shapes a plain value after a template document, node by node.

use std::collections::HashMap;

use crate::edit::{is_numeric, scalar as number_scalar, typed_numbers, Number};
use crate::error::{EditError, Result};
use crate::path::{Path, Seg};
use crate::shape;
use crate::types::{Document, Flag, Node, Typed, Val, Version, WireType};
use crate::value::Value;

/// A template node: its type, flag and payload.
type Hint<'a> = (WireType, Option<Flag>, &'a Val);

impl Document {
    /// `value` with the wire shape of `template` where paths line up: members by name, items by
    /// index (extra items borrow the last item's shape). Anything else gets the saver's layout.
    /// A number keeps its template's type family or fails with the lossy edit error; so does nesting past `MAX_DEPTH`.
    pub fn from_value_like(value: &Value, template: &Document) -> Result<Document> {
        shape::check_depth(value, 0)?;
        let version = template.header.version;
        let hint = (template.root.ty, template.root.flag, &template.root.value);
        let root = node_like(value, Some(hint), version, &mut Vec::new())?;
        Ok(Document { header: template.header, strings: template.strings.clone(), root })
    }
}

/// `value` shaped after `old`, a node found at `at`; the caller has checked the depth.
pub(crate) fn node_after(value: &Value, old: &Node, version: Version, mut at: Vec<Seg>) -> std::result::Result<Node, EditError> {
    node_like(value, Some((old.ty, old.flag, &old.value)), version, &mut at)
}

/// `value` shaped as one item of a typed array of `elem`; `None` when it does not fit that element type.
pub(crate) fn item_after(
    value: &Value,
    elem: WireType,
    old: &Val,
    version: Version,
    mut at: Vec<Seg>,
) -> std::result::Result<Option<(WireType, Val)>, EditError> {
    shape_as(value, elem, old, version, &mut at)
}

fn lossy(at: &[Seg], value: Number, ty: WireType) -> EditError {
    EditError::Lossy { path: Path(at.to_vec()), value, ty }
}

pub(crate) fn number_of(v: &Value) -> Option<Number> {
    match *v {
        Value::Int(i) => Some(Number::Int(i)),
        Value::UInt(u) => Some(Number::UInt(u)),
        Value::Double(d) => Some(Number::Double(d)),
        _ => None,
    }
}

fn node_like(v: &Value, hint: Option<Hint<'_>>, version: Version, at: &mut Vec<Seg>) -> std::result::Result<Node, EditError> {
    if let Some((ty, flag, hval)) = hint {
        if let Some((ty, value)) = shape_as(v, ty, hval, version, at)? {
            // A flag only survives on the type it was found on.
            let flag = flag.filter(|f| f.allowed_on(ty));
            return Ok(Node { ty, flag, value });
        }
    }
    Ok(shape::build(v, version))
}

fn shape_as(v: &Value, ty: WireType, hval: &Val, version: Version, at: &mut Vec<Seg>) -> std::result::Result<Option<(WireType, Val)>, EditError> {
    Ok(match (v, hval) {
        (Value::Array(items), Val::Array(h)) if !h.is_empty() || items.is_empty() => {
            let mut nodes = Vec::with_capacity(items.len());
            for (i, it) in items.iter().enumerate() {
                at.push(Seg::Index(i));
                nodes.push(node_like(it, h.get(i).or(h.last()).map(|n| (n.ty, n.flag, &n.value)), version, at)?);
                at.pop();
            }
            Some((WireType::Array, Val::Array(nodes)))
        }
        (Value::Array(items), Val::Typed(t)) if !items.is_empty() => match typed_items(items, t, version, at)? {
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
                at.push(Seg::Key(k.clone()));
                nodes.push((k.clone(), node_like(mv, hint, version, at)?));
                at.pop();
            }
            Some((WireType::Object, Val::Object(nodes)))
        }
        (Value::Array(_) | Value::Object(_), _) => None,
        _ => scalar(v, ty, version, at)?,
    })
}

/// Items under the template's shared element type; numbers widen until all fit.
fn typed_items(items: &[Value], t: &Typed, version: Version, at: &mut Vec<Seg>) -> std::result::Result<Option<(WireType, Vec<Val>)>, EditError> {
    let container = matches!(t.elem, WireType::Object | WireType::Array) || t.elem.is_typed_array();
    if container {
        let mut out = Vec::with_capacity(items.len());
        for (i, it) in items.iter().enumerate() {
            let Some(h) = t.items.get(i).or(t.items.last()) else { return Ok(None) };
            at.push(Seg::Index(i));
            let shaped = shape_as(it, t.elem, h, version, at)?;
            at.pop();
            match shaped {
                Some((ty, val)) if ty == t.elem => out.push(val),
                _ => return Ok(None),
            }
        }
        return Ok(Some((t.elem, out)));
    }
    if is_numeric(t.elem) {
        let Some(nums) = items.iter().map(number_of).collect::<Option<Vec<_>>>() else { return Ok(None) };
        if let Some(shaped) = typed_numbers(t.elem, &nums) {
            return Ok(Some(shaped));
        }
        // The first number no type of the family can hold names the failure.
        let culprit = nums.iter().position(|&n| typed_numbers(t.elem, &[n]).is_none());
        return match culprit {
            Some(i) => {
                at.push(Seg::Index(i));
                Err(lossy(at, nums[i], t.elem))
            }
            None => Ok(None),
        };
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
    match ty {
        WireType::True | WireType::False => Some(WireType::Bool),
        _ => None,
    }
}

/// A lone scalar under the template type: numbers follow the shared edit rule, constants are re-chosen as the saver would.
fn scalar(v: &Value, ty: WireType, version: Version, at: &[Seg]) -> std::result::Result<Option<(WireType, Val)>, EditError> {
    if let Some(n) = number_of(v).filter(|_| is_numeric(ty)) {
        return number_scalar(ty, n, version).map(Some).ok_or_else(|| lossy(at, n, ty));
    }
    let chosen = match (v, ty) {
        (Value::Bool(b), WireType::True | WireType::False) => Some(if *b { WireType::True } else { WireType::False }),
        _ => None,
    };
    if let Some(t) = chosen {
        return Ok(exact(v, t).map(|val| (t, val)));
    }
    Ok(exact(v, ty).map(|val| (ty, val)))
}

/// `v` stored under exactly `ty`, for the types that are not numbers.
fn exact(v: &Value, ty: WireType) -> Option<Val> {
    use WireType as T;
    match (ty, v) {
        (T::Null, Value::Null) | (T::True, Value::Bool(true)) | (T::False, Value::Bool(false)) => Some(Val::None),
        (T::Bool, Value::Bool(b)) => Some(Val::Bool(u8::from(*b))),
        (T::String, Value::String(s)) => Some(Val::String(s.clone())),
        (T::Blob, Value::Blob(b)) => Some(Val::Blob(b.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::EditError;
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
                ("arr", typed(WireType::ArrayTypedAux, WireType::Float, vec![Val::Float(0.5)])),
                ("ints", typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(7)])),
            ]),
            Version::V5,
        );
        let v = Value::Object(vec![
            ("f".into(), Value::Double(1e300)),
            ("arr".into(), Value::Array(vec![Value::Double(0.25), Value::Double(1e300)])),
            ("ints".into(), Value::Array(vec![Value::Int(1), Value::Int(1 << 40)])),
        ]);
        let d = like(&v, &t);
        assert_eq!(d.to_value(), v);
        let Val::Object(m) = &d.root.value else { panic!() };
        assert_eq!(m[0].1.ty, WireType::Double);
        assert!(matches!(&m[1].1.value, Val::Typed(Typed { elem: WireType::Double, .. })));
        assert!(matches!(&m[2].1.value, Val::Typed(Typed { elem: WireType::Int64, .. })));
        assert_eq!(crate::decode(&d.encode().unwrap()).unwrap().to_value(), v);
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

    fn lossy_path(r: Result<Document>) -> String {
        match r {
            Err(crate::Error::Edit(EditError::Lossy { path, .. })) => path.to_string(),
            other => panic!("expected a lossy edit error, got {other:?}"),
        }
    }

    fn one(name: &str, ty: WireType, val: Val, version: Version) -> Document {
        doc(obj(vec![(name, Node::new(ty, val))]), version)
    }

    fn member_of(d: &Document) -> (WireType, Val) {
        let Val::Object(m) = &d.root.value else { panic!() };
        (m[0].1.ty, m[0].1.value.clone())
    }

    fn with(v: Value) -> Value {
        Value::Object(vec![("m_nCount".into(), v)])
    }

    #[test]
    fn an_integral_double_stays_in_its_integer_field() {
        let t = one("m_nCount", WireType::Int32, Val::Int(1), Version::V5);
        assert_eq!(member_of(&like(&with(Value::Double(3.0)), &t)), (WireType::Int32, Val::Int(3)));
        assert_eq!(member_of(&like(&with(Value::Double(-0.0)), &t)), (WireType::Int32, Val::Int(0)));
        assert_eq!(member_of(&like(&with(Value::Double(4e9)), &t)), (WireType::Int64, Val::Int(4_000_000_000)));
        let u = one("m_nCount", WireType::UInt16, Val::UInt(1), Version::V5);
        assert_eq!(member_of(&like(&with(Value::Double(9.0)), &u)), (WireType::UInt16, Val::UInt(9)));
    }

    #[test]
    fn a_lossy_number_is_an_error_with_its_path() {
        let t = one("m_nCount", WireType::Int32, Val::Int(1), Version::V5);
        for bad in [Value::Double(2.5), Value::Double(f64::NAN), Value::Double(f64::INFINITY), Value::Double(1e300), Value::UInt(u64::MAX)] {
            assert_eq!(lossy_path(Document::from_value_like(&with(bad), &t)), "m_nCount");
        }
        let u = one("m_nCount", WireType::UInt32, Val::UInt(1), Version::V5);
        assert_eq!(lossy_path(Document::from_value_like(&with(Value::Int(-1)), &u)), "m_nCount");
        assert_eq!(lossy_path(Document::from_value_like(&with(Value::Double(-1.0)), &u)), "m_nCount");
        // Nested: the path names the member inside an array item.
        let item = |n: Node| Node::new(WireType::Object, Val::Object(vec![("m_nCount".into(), n)]));
        let nested = doc(obj(vec![("m_Ops", Node::new(WireType::Array, Val::Array(vec![item(Node::new(WireType::Int16, Val::Int(1)))])))]), Version::V5);
        let ops = |c: f64| Value::Object(vec![("m_Ops".into(), Value::Array(vec![Value::Object(vec![("m_nCount".into(), Value::Double(c))]); 2]))]);
        assert!(Document::from_value_like(&ops(1.0), &nested).is_ok());
        assert_eq!(lossy_path(Document::from_value_like(&ops(0.5), &nested)), "m_Ops[0].m_nCount");
        // A non-number still takes the saver's layout instead of failing.
        assert_eq!(member_of(&like(&with(Value::String("x".into())), &t)).0, WireType::String);
    }

    #[test]
    fn an_integer_in_a_float_field_keeps_the_float_type() {
        let one_d = one("m_nCount", WireType::DoubleOne, Val::None, Version::V5);
        assert_eq!(member_of(&like(&with(Value::Int(1)), &one_d)).0, WireType::DoubleOne);
        assert_eq!(member_of(&like(&with(Value::UInt(1)), &one_d)).0, WireType::DoubleOne);
        assert_eq!(member_of(&like(&with(Value::Int(0)), &one_d)).0, WireType::DoubleZero);
        assert_eq!(member_of(&like(&with(Value::UInt(7)), &one_d)), (WireType::Double, Val::Double(7.0)));
        let d = one("m_nCount", WireType::Double, Val::Double(0.5), Version::V5);
        assert_eq!(member_of(&like(&with(Value::UInt(7)), &d)), (WireType::Double, Val::Double(7.0)));
        assert_eq!(lossy_path(Document::from_value_like(&with(Value::Int((1 << 53) + 1)), &d)), "m_nCount");
        let f = one("m_nCount", WireType::Float, Val::Float(0.5), Version::V5);
        assert_eq!(member_of(&like(&with(Value::Int(1 << 24)), &f)), (WireType::Float, Val::Float(16_777_216.0)));
        assert_eq!(lossy_path(Document::from_value_like(&with(Value::Int((1 << 24) + 1)), &f)), "m_nCount");
    }

    #[test]
    fn typed_numeric_arrays_keep_their_family() {
        let d = typed(WireType::ArrayTypedAux, WireType::Double, vec![Val::Double(0.5)]);
        let t = doc(obj(vec![("a", d)]), Version::V5);
        let v = Value::Object(vec![("a".into(), Value::Array(vec![Value::Int(1), Value::Int(2), Value::UInt(3)]))]);
        let Val::Object(m) = like(&v, &t).root.value else { panic!() };
        assert_eq!(m[0].1.ty, WireType::ArrayTypedAux);
        assert_eq!(m[0].1.value, Val::Typed(Typed { elem: WireType::Double, flag: None, items: vec![Val::Double(1.0), Val::Double(2.0), Val::Double(3.0)] }));
        let ints = doc(obj(vec![("a", typed(WireType::ArrayTypedAux, WireType::Int32, vec![Val::Int(1)]))]), Version::V5);
        let whole = Value::Object(vec![("a".into(), Value::Array(vec![Value::Double(1.0), Value::Double(2.0)]))]);
        let Val::Object(m) = like(&whole, &ints).root.value else { panic!() };
        assert_eq!(m[0].1.value, Val::Typed(Typed { elem: WireType::Int32, flag: None, items: vec![Val::Int(1), Val::Int(2)] }));
        let frac = Value::Object(vec![("a".into(), Value::Array(vec![Value::Double(1.0), Value::Double(2.5)]))]);
        assert_eq!(lossy_path(Document::from_value_like(&frac, &ints)), "a[1]");
    }
}
