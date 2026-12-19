//! The saver's choices for new values: scalar codes, array kinds and element types.

use crate::error::{Error, Result};
use crate::read::MAX_DEPTH;
use crate::types::{Node, Typed, Val, Version, WireType};
use crate::value::Value;

pub(crate) fn int(i: i64) -> WireType {
    match i {
        0 => WireType::Int64Zero,
        1 => WireType::Int64One,
        _ if i32::try_from(i).is_ok() => WireType::Int32,
        _ => WireType::Int64,
    }
}

/// v4 has no unsigned constants.
pub(crate) fn uint(u: u64, version: Version) -> WireType {
    match u {
        0 if version == Version::V5 => WireType::UInt32Zero,
        1 if version == Version::V5 => WireType::UInt32One,
        _ if u32::try_from(u).is_ok() => WireType::UInt32,
        _ => WireType::UInt64,
    }
}

// Compared with ==, so -0.0 becomes the zero constant too and NaN stays a double.
pub(crate) fn double(d: f64) -> WireType {
    if d == 0.0 {
        WireType::DoubleZero
    } else if d == 1.0 {
        WireType::DoubleOne
    } else {
        WireType::Double
    }
}

/// Basic type as the saver groups them, for the uniform-array test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Basic {
    Null,
    Bool,
    Int,
    UInt,
    Double,
    String,
    Blob,
    Array,
    Object,
}

fn basic(v: &Value) -> Basic {
    match v {
        Value::Null => Basic::Null,
        Value::Bool(_) => Basic::Bool,
        Value::Int(_) => Basic::Int,
        Value::UInt(_) => Basic::UInt,
        Value::Double(_) => Basic::Double,
        Value::String(_) => Basic::String,
        Value::Blob(_) => Basic::Blob,
        Value::Array(_) => Basic::Array,
        Value::Object(_) => Basic::Object,
    }
}

/// The element type one item asks for inside a typed array.
fn candidate(v: &Value, version: Version) -> WireType {
    match v {
        Value::Null => WireType::Null,
        Value::Bool(true) => WireType::True,
        Value::Bool(false) => WireType::False,
        Value::Int(i) if i32::try_from(*i).is_ok() => WireType::Int32,
        Value::Int(_) => WireType::Int64,
        Value::UInt(u) if u32::try_from(*u).is_ok() => WireType::UInt32,
        Value::UInt(_) => WireType::UInt64,
        Value::Double(_) => WireType::Double,
        Value::String(_) => WireType::String,
        Value::Blob(_) => WireType::Blob,
        Value::Array(a) => kind(a, version).0,
        Value::Object(_) => WireType::Object,
    }
}

/// The array's own type code and, when it is typed, its element type; no nodes are built.
fn kind(items: &[Value], version: Version) -> (WireType, Option<WireType>) {
    let Some(first) = items.first() else {
        return (WireType::Array, None);
    };
    let b = basic(first);
    if items.iter().any(|v| basic(v) != b) {
        return (WireType::Array, None);
    }
    let c = candidate(first, version);
    let elem = if items[1..].iter().all(|v| candidate(v, version) == c) {
        c
    } else {
        match b {
            Basic::Bool => WireType::Bool,
            Basic::Int => WireType::Int64,
            Basic::UInt => WireType::UInt64,
            _ => WireType::Array,
        }
    };
    let numeric = matches!(b, Basic::Int | Basic::UInt | Basic::Double);
    let ty = if items.len() > 255 {
        WireType::ArrayTyped
    } else if numeric && version == Version::V5 {
        WireType::ArrayTypedAux
    } else {
        WireType::ArrayTypedByteLength
    };
    (ty, Some(elem))
}

/// Containers nest at most `MAX_DEPTH` deep, as the reader and writer allow; stops at the limit.
pub(crate) fn check_depth(v: &Value, depth: usize) -> Result<()> {
    if !matches!(v, Value::Array(_) | Value::Object(_)) {
        return Ok(());
    }
    if depth >= MAX_DEPTH {
        return Err(Error::TooDeep(MAX_DEPTH));
    }
    match v {
        Value::Array(a) => a.iter().try_for_each(|c| check_depth(c, depth + 1)),
        Value::Object(m) => m.iter().try_for_each(|(_, c)| check_depth(c, depth + 1)),
        _ => Ok(()),
    }
}

impl Node {
    /// A node laid out as the game's saver would write this value; fails if it nests deeper than `MAX_DEPTH`.
    pub fn from_value(v: &Value, version: Version) -> Result<Node> {
        check_depth(v, 0)?;
        Ok(build(v, version))
    }
}

pub(crate) fn build(v: &Value, version: Version) -> Node {
    match v {
        Value::Null => Node::new(WireType::Null, Val::None),
        Value::Bool(b) => Node::new(if *b { WireType::True } else { WireType::False }, Val::None),
        Value::Int(i) => scalar(int(*i), Val::Int(*i)),
        Value::UInt(u) => scalar(uint(*u, version), Val::UInt(*u)),
        Value::Double(d) => scalar(double(*d), Val::Double(*d)),
        Value::String(s) => Node::new(WireType::String, Val::String(s.clone())),
        Value::Blob(b) => Node::new(WireType::Blob, Val::Blob(b.clone())),
        Value::Array(items) => array(items, version),
        Value::Object(m) => Node::new(WireType::Object, Val::Object(m.iter().map(|(k, v)| (k.clone(), build(v, version))).collect())),
    }
}

fn scalar(ty: WireType, v: Val) -> Node {
    Node::new(ty, if ty.is_constant() { Val::None } else { v })
}

/// Uniform arrays become typed: over 255 items type 10, else 25 for numbers (v5) or 24.
fn array(items: &[Value], version: Version) -> Node {
    match kind(items, version) {
        (ty, Some(elem)) => Node::new(ty, Val::Typed(Typed { elem, flag: None, items: items.iter().map(|v| item(v, elem, version)).collect() })),
        (ty, None) => Node::new(ty, Val::Array(items.iter().map(|v| build(v, version)).collect())),
    }
}

fn item(v: &Value, elem: WireType, version: Version) -> Val {
    match (v, elem) {
        (Value::Array(a), WireType::Array) => Val::Array(a.iter().map(|v| build(v, version)).collect()),
        (_, t) if t.is_constant() => Val::None,
        (Value::Bool(b), _) => Val::Bool(u8::from(*b)),
        (Value::Int(i), _) => Val::Int(*i),
        (Value::UInt(u), _) => Val::UInt(*u),
        (Value::Double(d), _) => Val::Double(*d),
        (v, _) => build(v, version).value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn build(v: &Value, version: Version) -> Node {
        Node::from_value(v, version).unwrap()
    }

    fn ty(v: &Value, version: Version) -> WireType {
        build(v, version).ty
    }

    #[test]
    fn scalars_use_the_saver_codes() {
        use WireType as T;
        assert_eq!(ty(&Value::Int(0), Version::V5), T::Int64Zero);
        assert_eq!(ty(&Value::Int(1), Version::V5), T::Int64One);
        assert_eq!(ty(&Value::Int(-7), Version::V5), T::Int32);
        assert_eq!(ty(&Value::Int(1 << 40), Version::V5), T::Int64);
        assert_eq!(ty(&Value::UInt(1), Version::V5), T::UInt32One);
        assert_eq!(ty(&Value::UInt(1), Version::V4), T::UInt32);
        assert_eq!(ty(&Value::UInt(u64::MAX), Version::V5), T::UInt64);
        assert_eq!(ty(&Value::Double(-0.0), Version::V5), T::DoubleZero);
        assert_eq!(ty(&Value::Double(1.0), Version::V5), T::DoubleOne);
        assert_eq!(ty(&Value::Double(0.5), Version::V5), T::Double);
        assert_eq!(ty(&Value::Double(f64::NAN), Version::V5), T::Double);
        assert_eq!(ty(&Value::Bool(false), Version::V5), T::False);
    }

    #[test]
    fn arrays_follow_the_saver() {
        use WireType as T;
        let ints = Value::Array(vec![Value::Int(0), Value::Int(5)]);
        let n = build(&ints, Version::V5);
        assert_eq!(n.ty, T::ArrayTypedAux);
        assert_eq!(n.value, Val::Typed(Typed { elem: T::Int32, flag: None, items: vec![Val::Int(0), Val::Int(5)] }));
        assert_eq!(ty(&ints, Version::V4), T::ArrayTypedByteLength);
        let mixed = Value::Array(vec![Value::Int(1), Value::Int(1 << 40)]);
        assert!(matches!(build(&mixed, Version::V5).value, Val::Typed(Typed { elem: T::Int64, .. })));
        let big = Value::Array(vec![Value::Double(0.5); 256]);
        assert_eq!(ty(&big, Version::V5), T::ArrayTyped);
        let falses = Value::Array(vec![Value::Bool(false); 3]);
        assert_eq!(build(&falses, Version::V5).value, Val::Typed(Typed { elem: T::False, flag: None, items: vec![Val::None; 3] }));
        let bools = Value::Array(vec![Value::Bool(false), Value::Bool(true)]);
        assert_eq!(build(&bools, Version::V5).value, Val::Typed(Typed { elem: T::Bool, flag: None, items: vec![Val::Bool(0), Val::Bool(1)] }));
        assert_eq!(ty(&Value::Array(vec![Value::Int(1), Value::String("a".into())]), Version::V5), T::Array);
        assert_eq!(ty(&Value::Array(Vec::new()), Version::V5), T::Array);
        let nested = Value::Array(vec![ints.clone(), Value::Array(vec![Value::Int(2)])]);
        assert!(matches!(build(&nested, Version::V5).value, Val::Typed(Typed { elem: T::ArrayTypedAux, .. })));
        let ragged = Value::Array(vec![ints, Value::Array(vec![Value::String("s".into())])]);
        assert!(matches!(build(&ragged, Version::V5).value, Val::Typed(Typed { elem: T::Array, .. })));
    }

    #[test]
    fn depth_is_bounded() {
        let nest = |n: usize| (0..n).fold(Value::Int(1), |v, _| Value::Array(vec![v]));
        assert!(Node::from_value(&nest(MAX_DEPTH), Version::V5).is_ok());
        assert!(matches!(Node::from_value(&nest(MAX_DEPTH + 1), Version::V5), Err(Error::TooDeep(MAX_DEPTH))));
        let objs = (0..MAX_DEPTH + 1).fold(Value::Null, |v, _| Value::Object(vec![("k".into(), v)]));
        assert!(matches!(Node::from_value(&objs, Version::V4), Err(Error::TooDeep(_))));
        // A hand-built value far deeper than the stack could recurse through.
        let deep = nest(200_000);
        assert!(Node::from_value(&deep, Version::V5).is_err());
        std::mem::forget(deep);
    }
}
