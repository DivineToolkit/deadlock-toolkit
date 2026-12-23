//! Lists, embedded classes and pointers as values: what a texture layer or a control point set is made of.

use s2_kv3::{Node, NodeRef, Typed, Val, Value as Kv, Version, WireType};

use super::kv::{self, node_ref, shape, Members};
use super::object::class_for;
use super::{ObjectRef, Value, ValueError};
use crate::schema::{schema, Type};

/// An instance of a schema class by value: its class and the fields it stores. Two are equal when they are of one class
/// and store the same fields with equal values, in any order. Keys the engine never reads are not part of it.
#[derive(Debug, Clone)]
pub struct ObjectValue {
    class: &'static str,
    fields: Vec<(&'static str, Value)>,
}

impl PartialEq for ObjectValue {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class && self.fields.len() == other.fields.len() && self.fields.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl ObjectValue {
    /// An instance with no field stored: the engine reads every default.
    pub fn new(class: &str) -> Result<ObjectValue, ValueError> {
        let c = schema().class(class).ok_or_else(|| ValueError::UnknownClass(class.to_owned()))?;
        Ok(ObjectValue { class: c.name, fields: Vec::new() })
    }

    pub fn class(&self) -> &'static str {
        self.class
    }

    /// The stored fields, each once.
    pub fn fields(&self) -> impl Iterator<Item = (&'static str, &Value)> {
        self.fields.iter().map(|(k, v)| (*k, v))
    }

    /// The stored value; `None` when absent.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
    }

    /// Sets a field; an error when the class has none of that name or it cannot hold the value.
    pub fn set(&mut self, name: &str, value: Value) -> Result<(), ValueError> {
        let field = self.field(name)?;
        value.check(field.ty, field.name)?;
        match self.fields.iter_mut().find(|(k, _)| *k == name) {
            Some((_, v)) => *v = value,
            None => self.fields.push((field.name, value)),
        }
        Ok(())
    }

    /// Takes a field out, so the engine reads its default.
    pub fn reset(&mut self, name: &str) -> Option<Value> {
        let at = self.fields.iter().position(|(k, _)| *k == name)?;
        Some(self.fields.remove(at).1)
    }

    fn field(&self, name: &str) -> Result<&'static crate::schema::Field, ValueError> {
        schema().field(self.class, name).map(|(_, f)| f).ok_or_else(|| ValueError::UnknownField { class: self.class, field: name.to_owned() })
    }

    pub(super) fn of(o: &ObjectRef<'_>) -> Result<ObjectValue, ValueError> {
        let class = o.class().name;
        let mut fields = Vec::new();
        for (k, n) in o.found() {
            // A key the schema does not have is never read.
            let Some((_, f)) = schema().field(class, k) else { continue };
            fields.push((f.name, Value::read(f.ty, n)?));
        }
        Ok(ObjectValue { class, fields })
    }

    pub(super) fn read(declared: &'static str, n: NodeRef<'_>) -> Result<ObjectValue, ValueError> {
        let Val::Object(m) = n.value else { return Err(shape("an object", n)) };
        ObjectValue::of(&ObjectRef::of(declared, m)?)
    }

    pub(super) fn check(&self, declared: &str, ty: Type, field: &'static str) -> Result<(), ValueError> {
        if !schema().derives_from(self.class, declared) {
            return Err(ValueError::WrongType { field, ty, wanted: self.class });
        }
        self.fields.iter().try_for_each(|(k, v)| {
            let f = self.field(k)?;
            v.check(f.ty, f.name)
        })
    }

    pub(super) fn to_node(&self, declared: &'static str, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
        let mut m = match current.map(|n| &n.value) {
            Some(Val::Object(m)) if class_for(declared, m).is_ok_and(|c| c.name == self.class) => m.clone(),
            _ if self.class == declared => Members::new(),
            _ => vec![("_class".to_owned(), Node::new(WireType::String, Val::String(self.class.to_owned())))],
        };
        m.retain(|(k, _)| k == "_class" || self.get(k).is_some() || schema().field(self.class, k).is_none());
        for (k, v) in &self.fields {
            let old = m.iter().find(|(name, _)| name == k).map(|(_, n)| n);
            let node = v.to_node(self.field(k)?.ty, old, version)?;
            kv::put(&mut m, k, node);
        }
        Ok(Node::new(WireType::Object, Val::Object(m)))
    }
}

pub(super) fn read_list(item: Type, n: NodeRef<'_>) -> Result<Vec<Value>, ValueError> {
    kv::items(n).ok_or_else(|| shape("a list", n))?.into_iter().map(|i| Value::read(item, i)).collect()
}

pub(super) fn list_node(items: &[Value], item: Type, current: Option<&Node>, version: Version) -> Result<Node, ValueError> {
    let old: Vec<Node> =
        current.and_then(|c| kv::items(node_ref(c))).unwrap_or_default().into_iter().map(|i| Node { ty: i.ty, flag: i.flag, value: i.value.clone() }).collect();
    let nodes = items.iter().enumerate().map(|(i, v)| v.to_node(item, old.get(i), version)).collect::<Result<Vec<_>, _>>()?;
    let plain = matches!(current.map(|c| &c.value), Some(Val::Array(a)) if !a.is_empty());
    let object = |n: &Node| n.ty == WireType::Object && n.flag.is_none();
    if !nodes.is_empty() && !plain && nodes.iter().all(object) {
        let ty = if nodes.len() > 255 { WireType::ArrayTyped } else { WireType::ArrayTypedByteLength };
        return Ok(Node::new(ty, Val::Typed(Typed { elem: WireType::Object, flag: None, items: nodes.into_iter().map(|n| n.value).collect() })));
    }
    if nodes.iter().any(|n| n.flag.is_some() || matches!(n.ty, WireType::Object | WireType::Null)) {
        return Ok(Node::new(WireType::Array, Val::Array(nodes)));
    }
    kv::build_after(&Kv::Array(nodes.iter().map(Node::to_value).collect()), current, version, |n| read_list(item, n).as_deref() == Ok(items))
}
