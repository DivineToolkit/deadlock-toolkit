//! Reads and edits by path, keeping each node's wire shape.

use crate::error::EditError;
use crate::path::{Path, Seg};
use crate::read::MAX_DEPTH;
use crate::shape;
use crate::types::{Document, Flag, Node, Typed, Val, Version, WireType};
use crate::value::{self, Value};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Number {
    Int(i64),
    UInt(u64),
    Double(f64),
}

impl From<i64> for Number {
    fn from(v: i64) -> Self {
        Number::Int(v)
    }
}

impl From<i32> for Number {
    fn from(v: i32) -> Self {
        Number::Int(v.into())
    }
}

impl From<u64> for Number {
    fn from(v: u64) -> Self {
        Number::UInt(v)
    }
}

impl From<u32> for Number {
    fn from(v: u32) -> Self {
        Number::UInt(v.into())
    }
}

impl From<f64> for Number {
    fn from(v: f64) -> Self {
        Number::Double(v)
    }
}

impl From<f32> for Number {
    fn from(v: f32) -> Self {
        Number::Double(v.into())
    }
}

/// A node or a typed-array item seen through a path.
#[derive(Debug, Clone, Copy)]
pub struct NodeRef<'a> {
    pub ty: WireType,
    pub flag: Option<Flag>,
    pub value: &'a Val,
}

impl NodeRef<'_> {
    pub fn to_value(&self) -> Value {
        value::of(self.ty, self.value)
    }

    pub fn as_f64(&self) -> Option<f64> {
        self.to_value().as_f64()
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.to_value().as_i64()
    }

    pub fn as_str(&self) -> Option<&str> {
        match self.value {
            Val::String(s) => Some(s),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Int,
    UInt,
    Real,
}

fn family(ty: WireType) -> Option<Family> {
    use WireType as T;
    match ty {
        T::Int8 | T::Int16 | T::Int32 | T::Int64 | T::Int64Zero | T::Int64One => Some(Family::Int),
        T::UInt8 | T::UInt16 | T::UInt32 | T::UInt64 | T::UInt32Zero | T::UInt32One => Some(Family::UInt),
        T::Float | T::Double | T::DoubleZero | T::DoubleOne => Some(Family::Real),
        _ => None,
    }
}

/// The number a numeric node holds.
fn number(ty: WireType, v: &Val) -> Option<Number> {
    use WireType as T;
    Some(match (ty, v) {
        (T::Int64Zero, _) => Number::Int(0),
        (T::Int64One, _) => Number::Int(1),
        (T::UInt32Zero, _) => Number::UInt(0),
        (T::UInt32One, _) => Number::UInt(1),
        (T::DoubleZero, _) => Number::Double(0.0),
        (T::DoubleOne, _) => Number::Double(1.0),
        (_, Val::Int(i)) => Number::Int(*i),
        (_, Val::UInt(u)) => Number::UInt(*u),
        (_, Val::Float(f)) => Number::Double(f64::from(*f)),
        (_, Val::Double(d)) => Number::Double(*d),
        _ => return None,
    })
}

// Exact conversions only: a fraction never lands in an integer node.
fn as_i64(n: Number) -> Option<i64> {
    match n {
        Number::Int(i) => Some(i),
        Number::UInt(u) => i64::try_from(u).ok(),
        Number::Double(d) if d.fract() == 0.0 && (-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&d) => Some(d as i64),
        Number::Double(_) => None,
    }
}

fn as_u64(n: Number) -> Option<u64> {
    match n {
        Number::Int(i) => u64::try_from(i).ok(),
        Number::UInt(u) => Some(u),
        Number::Double(d) if d.fract() == 0.0 && (0.0..1.844_674_407_370_955_2e19).contains(&d) => Some(d as u64),
        Number::Double(_) => None,
    }
}

fn as_f64(n: Number) -> Option<f64> {
    match n {
        Number::Int(i) => Some(i as f64).filter(|d| *d < 9.223_372_036_854_776e18 && *d as i64 == i),
        Number::UInt(u) => Some(u as f64).filter(|d| *d < 1.844_674_407_370_955_2e19 && *d as u64 == u),
        Number::Double(d) => Some(d),
    }
}

/// `n` stored under exactly `ty`, or `None` when `ty` cannot hold it.
fn fit(ty: WireType, n: Number) -> Option<Val> {
    use WireType as T;
    let int = |lo: i64, hi: i64| as_i64(n).filter(|i| (lo..=hi).contains(i)).map(Val::Int);
    let uint = |hi: u64| as_u64(n).filter(|u| *u <= hi).map(Val::UInt);
    match ty {
        T::Int8 => int(i8::MIN.into(), i8::MAX.into()),
        T::Int16 => int(i16::MIN.into(), i16::MAX.into()),
        T::Int32 => int(i32::MIN.into(), i32::MAX.into()),
        T::Int64 => int(i64::MIN, i64::MAX),
        T::UInt8 => uint(u8::MAX.into()),
        T::UInt16 => uint(u16::MAX.into()),
        T::UInt32 => uint(u32::MAX.into()),
        T::UInt64 => uint(u64::MAX),
        T::Float => as_f64(n).filter(|d| !d.is_finite() || (*d as f32).is_finite()).map(|d| Val::Float(d as f32)),
        T::Double => as_f64(n).map(Val::Double),
        T::Int64Zero | T::Int64One | T::UInt32Zero | T::UInt32One | T::DoubleZero | T::DoubleOne => {
            let (Some(a), Some(b)) = (as_f64(n), number(ty, &Val::None).and_then(as_f64)) else { return None };
            (a.to_bits() == b.to_bits()).then_some(Val::None)
        }
        _ => None,
    }
}

/// The next wider type of the same family; constants widen to the saver's choice.
fn wider(ty: WireType) -> Option<WireType> {
    use WireType as T;
    Some(match ty {
        T::Int8 => T::Int16,
        T::Int16 => T::Int32,
        T::Int32 | T::Int64Zero | T::Int64One => T::Int64,
        T::UInt8 => T::UInt16,
        T::UInt16 => T::UInt32,
        T::UInt32 | T::UInt32Zero | T::UInt32One => T::UInt64,
        T::Float | T::DoubleZero | T::DoubleOne => T::Double,
        _ => return None,
    })
}

/// A lone node: constants change code as the saver would, others keep or widen their width.
fn scalar(ty: WireType, n: Number, version: Version) -> Option<(WireType, Val)> {
    let fam = family(ty)?;
    if ty.is_constant() {
        let ty = match fam {
            Family::Int => shape::int(as_i64(n)?),
            Family::UInt => shape::uint(as_u64(n)?, version),
            Family::Real => shape::double(as_f64(n)?),
        };
        let value = match fam {
            _ if ty.is_constant() => Val::None,
            Family::Int => Val::Int(as_i64(n)?),
            Family::UInt => Val::UInt(as_u64(n)?),
            Family::Real => Val::Double(as_f64(n)?),
        };
        return Some((ty, value));
    }
    let mut t = ty;
    loop {
        if let Some(v) = fit(t, n) {
            return Some((t, v));
        }
        t = wider(t)?;
    }
}

/// Puts `n` at `index` of a typed array; widens every item when one no longer fits.
fn typed_set(t: &mut Typed, index: usize, n: Number) -> Option<()> {
    let fam = family(t.elem)?;
    if let Some(v) = fit(t.elem, n) {
        t.items[index] = v;
        return Some(());
    }
    let mut nums: Vec<Number> = t.items.iter().map(|v| number(t.elem, v)).collect::<Option<_>>()?;
    nums[index] = n;
    let mut elem = match fam {
        Family::Int => WireType::Int32,
        Family::UInt => WireType::UInt32,
        Family::Real => WireType::Double,
    };
    while !nums.iter().all(|&x| fit(elem, x).is_some()) {
        elem = wider(elem)?;
    }
    t.items = nums.into_iter().map(|x| fit(elem, x)).collect::<Option<_>>()?;
    t.elem = elem;
    Some(())
}

enum Target<'a> {
    Node(&'a mut Node),
    Item(&'a mut Typed, usize),
}

fn not_found(path: &Path) -> EditError {
    EditError::NotFound { path: path.clone() }
}

fn node_target<'a>(n: &'a mut Node, segs: &[Seg], path: &Path) -> Result<Target<'a>, EditError> {
    if too_long(path) {
        return Err(not_found(path));
    }
    match segs.split_first() {
        None => Ok(Target::Node(n)),
        Some((seg, rest)) => val_target(&mut n.value, seg, rest, path),
    }
}

fn val_target<'a>(v: &'a mut Val, seg: &Seg, rest: &[Seg], path: &Path) -> Result<Target<'a>, EditError> {
    match (v, seg) {
        (Val::Object(m), Seg::Key(k)) => {
            let n = m.iter_mut().find(|(name, _)| name == k).map(|(_, n)| n).ok_or_else(|| not_found(path))?;
            node_target(n, rest, path)
        }
        (Val::Array(a), Seg::Index(i)) => node_target(a.get_mut(*i).ok_or_else(|| not_found(path))?, rest, path),
        (Val::Typed(t), Seg::Index(i)) if *i < t.items.len() => match rest.split_first() {
            None => Ok(Target::Item(t, *i)),
            Some((seg, rest)) => val_target(&mut t.items[*i], seg, rest, path),
        },
        _ => Err(not_found(path)),
    }
}

// A path cannot be longer than the nesting a document may have.
fn too_long(path: &Path) -> bool {
    path.segs().len() > MAX_DEPTH
}

fn get_ref<'a>(ty: WireType, flag: Option<Flag>, v: &'a Val, segs: &[Seg]) -> Option<NodeRef<'a>> {
    let Some((seg, rest)) = segs.split_first() else { return Some(NodeRef { ty, flag, value: v }) };
    match (v, seg) {
        (Val::Object(m), Seg::Key(k)) => m.iter().find(|(name, _)| name == k).and_then(|(_, n)| get_ref(n.ty, n.flag, &n.value, rest)),
        (Val::Array(a), Seg::Index(i)) => a.get(*i).and_then(|n| get_ref(n.ty, n.flag, &n.value, rest)),
        (Val::Typed(t), Seg::Index(i)) => t.items.get(*i).and_then(|v| get_ref(t.elem, t.flag, v, rest)),
        _ => None,
    }
}

/// Fits `node` into a typed array's shared element type, widening numbers if needed.
fn typed_insert(t: &mut Typed, index: usize, node: Node) -> Result<(), WireType> {
    if t.items.is_empty() || (node.ty == t.elem && node.flag == t.flag) {
        if t.items.is_empty() {
            (t.elem, t.flag) = (node.ty, node.flag);
        }
        t.items.insert(index, node.value);
        return Ok(());
    }
    let n = number(node.ty, &node.value).ok_or(node.ty)?;
    if family(node.ty).is_none() || family(node.ty) != family(t.elem) {
        return Err(node.ty);
    }
    // A copy of the first item holds the slot; setting it widens the array if needed.
    t.items.insert(index, t.items[0].clone());
    if typed_set(t, index, n).is_none() {
        t.items.remove(index);
        return Err(node.ty);
    }
    Ok(())
}

impl Document {
    pub fn get(&self, path: &Path) -> Option<NodeRef<'_>> {
        if too_long(path) {
            return None;
        }
        get_ref(self.root.ty, self.root.flag, &self.root.value, path.segs())
    }

    /// Keeps the node's width unless the value does not fit; constants change code.
    pub fn set_number(&mut self, path: &Path, v: Number) -> Result<(), EditError> {
        let version = self.header.version;
        let lossy = |ty| EditError::Lossy { path: path.clone(), value: v, ty };
        match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) => {
                if family(n.ty).is_none() {
                    return Err(EditError::NotANumber { path: path.clone(), ty: n.ty });
                }
                let (ty, value) = scalar(n.ty, v, version).ok_or_else(|| lossy(n.ty))?;
                n.ty = ty;
                n.value = value;
            }
            Target::Item(t, i) => {
                if family(t.elem).is_none() {
                    return Err(EditError::NotANumber { path: path.clone(), ty: t.elem });
                }
                let elem = t.elem;
                typed_set(t, i, v).ok_or_else(|| lossy(elem))?;
            }
        }
        Ok(())
    }

    pub fn set_str(&mut self, path: &Path, s: &str) -> Result<(), EditError> {
        match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) if n.ty == WireType::String => n.value = Val::String(s.to_owned()),
            Target::Item(t, i) if t.elem == WireType::String => t.items[i] = Val::String(s.to_owned()),
            Target::Node(n) => return Err(EditError::NotAString { path: path.clone(), ty: n.ty }),
            Target::Item(t, _) => return Err(EditError::NotAString { path: path.clone(), ty: t.elem }),
        }
        Ok(())
    }

    /// Inserts into the array at `path`; a typed array over 255 items becomes type 10.
    pub fn insert(&mut self, path: &Path, index: usize, node: Node) -> Result<(), EditError> {
        let (ty, val, can_retype) = match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) => (&mut n.ty, &mut n.value, true),
            Target::Item(t, i) => (&mut t.elem, &mut t.items[i], false),
        };
        let len = match &*val {
            Val::Array(a) => a.len(),
            Val::Typed(t) => t.items.len(),
            _ => return Err(EditError::NotAnArray { path: path.clone(), ty: *ty }),
        };
        if index > len {
            return Err(EditError::Index { path: path.clone(), index, len });
        }
        match val {
            Val::Array(a) => a.insert(index, node),
            Val::Typed(t) => {
                if len == 255 && *ty != WireType::ArrayTyped && !can_retype {
                    return Err(EditError::ElementType { path: path.clone(), elem: *ty, got: WireType::ArrayTyped });
                }
                let elem = t.elem;
                typed_insert(t, index, node).map_err(|got| EditError::ElementType { path: path.clone(), elem, got })?;
                if t.items.len() > 255 {
                    *ty = WireType::ArrayTyped;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Removes and returns an item; an emptied typed array needs [`Document::normalize`] before encoding.
    pub fn remove(&mut self, path: &Path, index: usize) -> Result<Node, EditError> {
        let (ty, val) = match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) => (n.ty, &mut n.value),
            Target::Item(t, i) => (t.elem, &mut t.items[i]),
        };
        let len = match &*val {
            Val::Array(a) => a.len(),
            Val::Typed(t) => t.items.len(),
            _ => return Err(EditError::NotAnArray { path: path.clone(), ty }),
        };
        if index >= len {
            return Err(EditError::Index { path: path.clone(), index, len });
        }
        Ok(match val {
            Val::Typed(t) => Node { ty: t.elem, flag: t.flag, value: t.items.remove(index) },
            Val::Array(a) => a.remove(index),
            _ => return Err(EditError::NotAnArray { path: path.clone(), ty }),
        })
    }

    /// The engine's rule a writer must not break: a typed array is never empty.
    pub fn normalize(&mut self) {
        normalize_node(&mut self.root, 0);
    }
}

// Below MAX_DEPTH nothing is visited; encode refuses such a document anyway.
fn normalize_node(n: &mut Node, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    normalize_val(&mut n.value, depth + 1);
    if matches!(&n.value, Val::Typed(t) if t.items.is_empty()) {
        *n = Node::new(WireType::Array, Val::Array(Vec::new()));
    }
}

fn normalize_val(v: &mut Val, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    match v {
        Val::Array(a) => a.iter_mut().for_each(|n| normalize_node(n, depth)),
        Val::Object(m) => m.iter_mut().for_each(|(_, n)| normalize_node(n, depth)),
        Val::Typed(t) => {
            t.items.iter_mut().for_each(|v| normalize_val(v, depth + 1));
            // An emptied inner array cannot keep the shared typed kind: all become plain arrays.
            if t.elem.is_typed_array() && t.items.iter().any(|i| matches!(i, Val::Typed(x) if x.items.is_empty())) {
                for item in &mut t.items {
                    if let Val::Typed(x) = std::mem::replace(item, Val::None) {
                        *item = Val::Array(x.items.into_iter().map(|value| Node { ty: x.elem, flag: x.flag, value }).collect());
                    }
                }
                t.elem = WireType::Array;
            }
        }
        _ => {}
    }
}
