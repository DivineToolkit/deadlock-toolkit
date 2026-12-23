//! Reads and edits by path, keeping each node's wire shape.

use crate::error::EditError;
use crate::like;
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

impl<'a> NodeRef<'a> {
    /// The bool of a true, false or stored bool node.
    pub fn as_bool(&self) -> Option<bool> {
        match (self.ty, self.value) {
            (WireType::True, _) => Some(true),
            (WireType::False, _) => Some(false),
            (WireType::Bool, Val::Bool(b)) => Some(*b != 0),
            _ => None,
        }
    }

    /// A whole number that fits `u64`; doubles give `None`.
    pub fn as_u64(&self) -> Option<u64> {
        match number(self.ty, self.value)? {
            Number::UInt(u) => Some(u),
            Number::Int(i) => u64::try_from(i).ok(),
            Number::Double(_) => None,
        }
    }

    /// The bytes of a blob node.
    pub fn as_blob(&self) -> Option<&'a [u8]> {
        match self.value {
            Val::Blob(b) => Some(b),
            _ => None,
        }
    }

    /// The members of an object in stored order, with duplicates; empty for any other node.
    pub fn members(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        let members: &'a [(String, Node)] = match self.value {
            Val::Object(m) => m,
            _ => &[],
        };
        members.iter().map(|(k, n)| (k.as_str(), NodeRef { ty: n.ty, flag: n.flag, value: &n.value }))
    }

    /// The items of an array, typed or not; empty for any other node.
    pub fn items(&self) -> impl Iterator<Item = NodeRef<'a>> + 'a {
        let (nodes, typed): (&'a [Node], Option<&'a Typed>) = match self.value {
            Val::Array(a) => (a, None),
            Val::Typed(t) => (&[], Some(t)),
            _ => (&[], None),
        };
        let plain = nodes.iter().map(|n| NodeRef { ty: n.ty, flag: n.flag, value: &n.value });
        plain.chain(typed.into_iter().flat_map(|t| t.items.iter().map(move |value| NodeRef { ty: t.elem, flag: t.flag, value })))
    }

    /// How many items an array or members an object has; 0 for any other node.
    pub fn len(&self) -> usize {
        match self.value {
            Val::Array(a) => a.len(),
            Val::Typed(t) => t.items.len(),
            Val::Object(m) => m.len(),
            _ => 0,
        }
    }

    /// Whether [`NodeRef::len`] is 0.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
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

/// Whether the type holds numbers.
pub(crate) fn is_numeric(ty: WireType) -> bool {
    family(ty).is_some()
}

/// The number a numeric node holds.
pub(crate) fn number(ty: WireType, v: &Val) -> Option<Number> {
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

// An integer must survive the trip into an f32; a double may round.
fn float_refuses(ty: WireType, n: Number) -> bool {
    let exact = |i: i128| (i as f32) as i128 == i;
    ty == WireType::Float
        && match n {
            Number::Int(i) => !exact(i.into()),
            Number::UInt(u) => !exact(u.into()),
            Number::Double(_) => false,
        }
}

/// A lone node: constants change code as the saver would, others keep or widen their width.
pub(crate) fn scalar(ty: WireType, n: Number, version: Version) -> Option<(WireType, Val)> {
    let fam = family(ty)?;
    if float_refuses(ty, n) {
        return None;
    }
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

/// Items stored under `elem`, widened to the saver's element type when one no longer fits.
pub(crate) fn typed_numbers(elem: WireType, nums: &[Number]) -> Option<(WireType, Vec<Val>)> {
    let fam = family(elem)?;
    if nums.iter().any(|&n| float_refuses(elem, n)) {
        return None;
    }
    if let Some(items) = nums.iter().map(|&n| fit(elem, n)).collect::<Option<Vec<_>>>() {
        return Some((elem, items));
    }
    let mut wide = match fam {
        Family::Int => WireType::Int32,
        Family::UInt => WireType::UInt32,
        Family::Real => WireType::Double,
    };
    while !nums.iter().all(|&x| fit(wide, x).is_some()) {
        wide = wider(wide)?;
    }
    Some((wide, nums.iter().map(|&x| fit(wide, x)).collect::<Option<_>>()?))
}

/// Puts `n` at `index` of a typed array; widens every item when one no longer fits.
fn typed_set(t: &mut Typed, index: usize, n: Number) -> Option<()> {
    family(t.elem)?;
    if float_refuses(t.elem, n) {
        return None;
    }
    if let Some(v) = fit(t.elem, n) {
        t.items[index] = v;
        return Some(());
    }
    let mut nums: Vec<Number> = t.items.iter().map(|v| number(t.elem, v)).collect::<Option<_>>()?;
    nums[index] = n;
    (t.elem, t.items) = typed_numbers(t.elem, &nums)?;
    Some(())
}

enum Target<'a> {
    Node(&'a mut Node),
    Item(&'a mut Typed, usize),
}

fn not_found(path: &Path) -> EditError {
    EditError::NotFound { path: path.clone() }
}

fn object_at<'a>(root: &'a mut Node, path: &Path) -> Result<&'a mut Vec<(String, Node)>, EditError> {
    let (ty, val) = match node_target(root, path.segs(), path)? {
        Target::Node(n) => (n.ty, &mut n.value),
        Target::Item(t, i) => (t.elem, &mut t.items[i]),
    };
    match val {
        Val::Object(m) => Ok(m),
        _ => Err(EditError::NotAnObject { path: path.clone(), ty }),
    }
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

/// Why a node cannot be put into a document at some depth.
enum Unfit {
    Version(WireType),
    Deep,
}

// Mirrors the reader and writer: a container at `MAX_DEPTH` or deeper is refused.
fn check_new(ty: WireType, v: &Val, version: Version, depth: usize) -> Result<(), Unfit> {
    let unknown = |t: WireType| version == Version::V4 && matches!(t, WireType::UInt32Zero | WireType::UInt32One | WireType::ArrayTypedAux);
    if unknown(ty) {
        return Err(Unfit::Version(ty));
    }
    if matches!(v, Val::Array(_) | Val::Object(_) | Val::Typed(_)) && depth >= MAX_DEPTH {
        return Err(Unfit::Deep);
    }
    match v {
        Val::Array(a) => a.iter().try_for_each(|n| check_new(n.ty, &n.value, version, depth + 1)),
        Val::Object(m) => m.iter().try_for_each(|(_, n)| check_new(n.ty, &n.value, version, depth + 1)),
        Val::Typed(t) if unknown(t.elem) => Err(Unfit::Version(t.elem)),
        Val::Typed(t) if matches!(t.elem, WireType::Object | WireType::Array) || t.elem.is_typed_array() => {
            t.items.iter().try_for_each(|i| check_new(t.elem, i, version, depth + 1))
        }
        _ => Ok(()),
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

    /// Keeps the node's width unless the value does not fit (constants change code); a double into a float node rounds to f32, an integer must be exact.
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
        self.check_node(path, &node)?;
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

    // A node going under the container at `path` must exist in this version and stay within the depth limit.
    fn check_node(&self, path: &Path, node: &Node) -> Result<(), EditError> {
        check_new(node.ty, &node.value, self.header.version, path.segs().len() + 1).map_err(|e| match e {
            Unfit::Version(ty) => EditError::NotInVersion { path: path.clone(), ty, version: 4 },
            Unfit::Deep => EditError::TooDeep { path: path.clone() },
        })
    }

    /// Sets a true, false or stored bool node, re-coded as the saver writes it.
    pub fn set_bool(&mut self, path: &Path, value: bool) -> Result<(), EditError> {
        let constant = if value { WireType::True } else { WireType::False };
        match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) if matches!(n.ty, WireType::True | WireType::False | WireType::Bool) => {
                n.ty = constant;
                n.value = Val::None;
            }
            Target::Item(t, i) if matches!(t.elem, WireType::True | WireType::False | WireType::Bool) => {
                let elem = t.elem;
                let mut flags: Vec<bool> = t.items.iter().map(|v| matches!(elem, WireType::True) || matches!(v, Val::Bool(b) if *b != 0)).collect();
                flags[i] = value;
                if flags.iter().all(|&b| b == value) {
                    (t.elem, t.items) = (constant, vec![Val::None; flags.len()]);
                } else {
                    (t.elem, t.items) = (WireType::Bool, flags.into_iter().map(|b| Val::Bool(u8::from(b))).collect());
                }
            }
            Target::Node(n) => return Err(EditError::NotABool { path: path.clone(), ty: n.ty }),
            Target::Item(t, _) => return Err(EditError::NotABool { path: path.clone(), ty: t.elem }),
        }
        Ok(())
    }

    /// Replaces the bytes of a blob node.
    pub fn set_blob(&mut self, path: &Path, bytes: &[u8]) -> Result<(), EditError> {
        match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) if n.ty == WireType::Blob => n.value = Val::Blob(bytes.to_vec()),
            Target::Item(t, i) if t.elem == WireType::Blob => t.items[i] = Val::Blob(bytes.to_vec()),
            Target::Node(n) => return Err(EditError::NotABlob { path: path.clone(), ty: n.ty }),
            Target::Item(t, _) => return Err(EditError::NotABlob { path: path.clone(), ty: t.elem }),
        }
        Ok(())
    }

    /// Replaces the subtree at `path`, shaped after the node it replaces as `from_value_like` does; numbers follow the `set_number` rule.
    pub fn set_value(&mut self, path: &Path, value: &Value) -> Result<(), EditError> {
        shape::check_depth(value, path.segs().len()).map_err(|_| EditError::TooDeep { path: path.clone() })?;
        let version = self.header.version;
        match node_target(&mut self.root, path.segs(), path)? {
            Target::Node(n) => {
                let new = like::node_after(value, n, version, path.segs().to_vec())?;
                *n = new;
            }
            Target::Item(t, i) => {
                let elem = t.elem;
                match value {
                    Value::Int(_) | Value::UInt(_) | Value::Double(_) if is_numeric(elem) => {
                        let n = like::number_of(value).ok_or_else(|| not_found(path))?;
                        return self.set_number(path, n);
                    }
                    Value::Bool(b) if matches!(elem, WireType::True | WireType::False | WireType::Bool) => return self.set_bool(path, *b),
                    _ => {}
                }
                match like::item_after(value, elem, &t.items[i], version, path.segs().to_vec())? {
                    Some((ty, val)) if ty == elem => t.items[i] = val,
                    other => {
                        let got = other.map_or_else(|| shape::build(value, version).ty, |(ty, _)| ty);
                        return Err(EditError::ElementType { path: path.clone(), elem, got });
                    }
                }
            }
        }
        Ok(())
    }

    /// Adds a member at the end of the object at `path`; the key must not exist yet.
    pub fn insert_member(&mut self, path: &Path, key: &str, node: Node) -> Result<(), EditError> {
        self.check_node(path, &node)?;
        let members = object_at(&mut self.root, path)?;
        if members.iter().any(|(k, _)| k == key) {
            return Err(EditError::MemberExists { path: path.clone().key(key) });
        }
        members.push((key.to_owned(), node));
        Ok(())
    }

    /// Removes and returns the first member with that key from the object at `path`.
    pub fn remove_member(&mut self, path: &Path, key: &str) -> Result<Node, EditError> {
        let members = object_at(&mut self.root, path)?;
        let at = members.iter().position(|(k, _)| k == key).ok_or_else(|| not_found(&path.clone().key(key)))?;
        Ok(members.remove(at).1)
    }

    /// Adds an item at the end of the array at `path`, as `insert` does.
    pub fn push(&mut self, path: &Path, node: Node) -> Result<(), EditError> {
        let target = self.get(path).ok_or_else(|| not_found(path))?;
        let len = match target.value {
            Val::Array(a) => a.len(),
            Val::Typed(t) => t.items.len(),
            _ => return Err(EditError::NotAnArray { path: path.clone(), ty: target.ty }),
        };
        self.insert(path, len, node)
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
