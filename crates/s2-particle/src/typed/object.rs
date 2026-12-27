//! Schema-checked views over class instances: the definition, functions and embedded objects.

use std::collections::HashSet;

use s2_kv3::{Node, NodeRef, Val, Version, MAX_DEPTH};

use super::defaults::{class_of, default_in, given_inside, DefaultSource, Given};
use super::kv::{self, node_ref, Members};
use super::value::set;
use super::{edit, list, ObjectValue, Part, Value, ValueError};
use crate::schema::{schema, Class, Field, Type};
use crate::view::Origin;

/// What a field reads as.
#[derive(Debug, Clone, PartialEq)]
pub enum Effective {
    /// Stored in the file.
    Stored(Value),
    /// Absent: the engine reads the default.
    Default(Value, DefaultSource),
    /// Absent, and its default is not known.
    Unknown,
}

impl Effective {
    pub fn value(&self) -> Option<&Value> {
        match self {
            Effective::Stored(v) | Effective::Default(v, _) => Some(v),
            Effective::Unknown => None,
        }
    }
}

/// A field of an object: its schema entry and the stored node, if any.
#[derive(Debug, Clone, Copy)]
pub struct FieldRef<'a> {
    /// The class that declares the field.
    pub owner: &'static Class,
    pub field: &'static Field,
    pub node: Option<NodeRef<'a>>,
}

fn lookup(class: &'static Class, name: &str) -> Result<(&'static Class, &'static Field), ValueError> {
    schema().field(class.name, name).ok_or_else(|| ValueError::UnknownField { class: class.name, field: name.to_owned() })
}

/// The class an object of a pointer or class type is: its `_class` when stored, else the declared class.
pub(super) fn class_for(declared: &'static str, members: &[(String, Node)]) -> Result<&'static Class, ValueError> {
    super::colors::step();
    let s = schema();
    let name = members.iter().find(|(k, _)| k == "_class").and_then(|(_, n)| kv::text(node_ref(n))).unwrap_or(declared);
    s.class(name).ok_or_else(|| ValueError::UnknownClass(name.to_owned()))
}

/// The class an embedded field or list item holds, if it holds objects.
fn object_class(ty: Type) -> Option<&'static str> {
    match ty {
        Type::Class(c) | Type::Pointer(c) => Some(c),
        Type::Vec(inner) => object_class(*inner),
        _ => None,
    }
}

/// An instance of a schema class as stored.
#[derive(Debug, Clone, Copy)]
pub struct ObjectRef<'a> {
    class: &'static Class,
    members: &'a [(String, Node)],
    origin: Origin,
    given: Given,
}

impl<'a> ObjectRef<'a> {
    pub(crate) fn new(class: &'static Class, members: &'a [(String, Node)]) -> Self {
        ObjectRef { class, members, origin: Origin::default(), given: &[] }
    }

    pub(super) fn with_origin(self, origin: Origin) -> Self {
        ObjectRef { origin, ..self }
    }

    pub(super) fn with_given(self, given: Given) -> Self {
        ObjectRef { given, ..self }
    }

    pub(super) fn given(&self) -> Given {
        self.given
    }

    pub(super) fn origin(&self) -> Origin {
        self.origin
    }

    /// An object inside this one.
    fn around<'b>(&self, inner: ObjectRef<'b>) -> ObjectRef<'b> {
        inner.with_origin(Origin { skips: None, ..self.origin })
    }

    pub(crate) fn of(declared: &'static str, members: &'a [(String, Node)]) -> Result<Self, ValueError> {
        Ok(ObjectRef::new(class_for(declared, members)?, members))
    }

    pub fn class(&self) -> &'static Class {
        self.class
    }

    pub(super) fn members(&self) -> &'a [(String, Node)] {
        self.members
    }

    /// Everything the object stores by value; an error names the first field that does not read.
    pub fn to_value(&self) -> Result<ObjectValue, ValueError> {
        ObjectValue::of(self)
    }

    /// The members as stored, `_class` left out.
    pub fn stored(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        self.members.iter().filter(|(k, _)| k != "_class").map(|(k, n)| (k.as_str(), node_ref(n)))
    }

    /// The stored members a lookup finds: a repeated key once, its first copy.
    pub(crate) fn found(&self) -> impl Iterator<Item = (&'a str, NodeRef<'a>)> + 'a {
        let mut seen = HashSet::new();
        self.stored().filter(move |(k, _)| seen.insert(*k))
    }

    /// Stored members the schema does not have; the engine never reads them.
    pub fn unknown_fields(&self) -> Vec<&'a str> {
        let class = self.class;
        self.stored().map(|(k, _)| k).filter(|k| lookup(class, k).is_err()).collect()
    }

    /// A field by name; an error when the class has no such field.
    pub fn field(&self, name: &str) -> Result<FieldRef<'a>, ValueError> {
        let (owner, field) = lookup(self.class, name)?;
        let found = self.members.iter().find(|(k, _)| {
            super::colors::step();
            k == name
        });
        let node = found.map(|(_, n)| node_ref(n));
        Ok(FieldRef { owner, field, node })
    }

    /// The stored value; `None` when absent.
    pub fn get(&self, name: &str) -> Result<Option<Value>, ValueError> {
        let f = self.field(name)?;
        f.node.map(|n| Value::read(f.field.ty, n)).transpose()
    }

    /// The value the engine reads: stored, or the default.
    pub fn effective(&self, name: &str) -> Result<Effective, ValueError> {
        let f = self.field(name)?;
        if let Some(n) = f.node {
            return Value::read(f.field.ty, n).map(Effective::Stored);
        }
        match default_in(self.given, f.owner, f.field) {
            Some((node, source)) => Value::read(f.field.ty, node_ref(&node)).map(|v| Effective::Default(v, source)),
            None => Ok(Effective::Unknown),
        }
    }

    /// An embedded object field, or an input stored as a table, as an instance of its class. An absent field reads as
    /// its default; an input stored bare (a number, a vector) has no members to show: read it with [`ObjectRef::effective`].
    pub fn object(&self, name: &str) -> Result<ObjectRef<'a>, ValueError> {
        let f = self.field(name)?;
        let c = class_of(f.field.ty).ok_or(ValueError::WrongType { field: f.field.name, ty: f.field.ty, wanted: "class or input" })?;
        let inner = |m| ObjectRef::of(c, m).map(|o| self.around(o).with_given(given_inside(self.given, f.field)));
        match f.node.map(|n| n.value) {
            None if matches!(f.field.ty, Type::Class(_)) => inner(&[]),
            None => Err(ValueError::NotAnObject(format!("{name} (absent: read its default with `effective`)"))),
            Some(Val::Object(m)) => inner(m),
            Some(_) => Err(ValueError::NotAnObject(name.to_owned())),
        }
    }

    /// The objects of a list field (`CUtlVector` of a class or of pointers); null pointers are left out.
    pub fn objects(&self, name: &str) -> Result<Vec<ObjectRef<'a>>, ValueError> {
        let f = self.field(name)?;
        let c = match f.field.ty {
            Type::Vec(inner) => object_class(*inner),
            _ => None,
        }
        .ok_or(ValueError::WrongType { field: f.field.name, ty: f.field.ty, wanted: "list of objects" })?;
        let Some(n) = f.node else { return Ok(Vec::new()) };
        let items = kv::items(n).ok_or_else(|| ValueError::NotAnObject(name.to_owned()))?;
        items
            .into_iter()
            .filter(|i| !matches!(i.ty, s2_kv3::WireType::Null))
            .map(|i| match i.value {
                Val::Object(m) => ObjectRef::of(c, m).map(|o| self.around(o)),
                _ => Err(ValueError::NotAnObject(name.to_owned())),
            })
            .collect()
    }
}

/// An instance of a schema class to edit. Every setter refuses what the engine would refuse or misread.
#[derive(Debug)]
pub struct ObjectMut<'a> {
    class: &'static Class,
    members: &'a mut Members,
    version: Version,
    /// Nesting of this object's container; the root is 0.
    depth: usize,
    /// The behavior version of the system.
    behavior: i64,
    given: Given,
}

impl<'a> ObjectMut<'a> {
    pub(crate) fn new(class: &'static Class, members: &'a mut Members, version: Version, depth: usize, behavior: i64) -> Self {
        ObjectMut { class, members, version, depth, behavior, given: &[] }
    }

    pub fn class(&self) -> &'static Class {
        self.class
    }

    pub fn as_ref(&self) -> ObjectRef<'_> {
        ObjectRef::new(self.class, self.members).with_origin(Origin { behavior: Some(self.behavior), skips: None }).with_given(self.given)
    }

    /// Sets a field; nothing changes when it already reads as the value, stored or by default. The function lists of a
    /// definition are not set whole: [`ParticleFile::insert_function`](crate::ParticleFile::insert_function) and its
    /// neighbours change them.
    pub fn set(&mut self, name: &str, value: &Value) -> Result<(), ValueError> {
        let (_, field) = lookup(self.class, name)?;
        value.check(field.ty, field.name)?;
        if let Some(list) = edit::function_list(self.class, name, field.ty) {
            return Err(ValueError::FunctionList(list));
        }
        let current = self.members.iter().find(|(k, _)| k == name).map(|(_, n)| n);
        let node = value.to_node(field.ty, current, self.version)?;
        if self.depth + kv::depth(&node) >= MAX_DEPTH {
            return Err(ValueError::TooDeep);
        }
        if current.is_none() && self.given.iter().any(|(k, _)| *k == name) {
            if self.as_ref().effective(name)?.value() != Some(value) {
                kv::put(self.members, name, node);
            }
            return Ok(());
        }
        set(self.members, self.class.name, name, value, self.version)
    }

    /// Removes a field so the engine reads its default; returns whether it was stored. The function lists of a definition
    /// are refused as in [`ObjectMut::set`].
    pub fn reset(&mut self, name: &str) -> Result<bool, ValueError> {
        let (_, field) = lookup(self.class, name)?;
        if let Some(list) = edit::function_list(self.class, name, field.ty) {
            return Err(ValueError::FunctionList(list));
        }
        let before = self.members.len();
        self.members.retain(|(k, _)| k != name);
        Ok(self.members.len() != before)
    }

    /// Removes a stored key the schema does not have, which the engine never reads (see
    /// [`ObjectRef::unknown_fields`]); refuses a schema field (reset it) and `_class`. Returns whether it was stored.
    pub fn remove_unknown(&mut self, name: &str) -> Result<bool, ValueError> {
        if name == "_class" || lookup(self.class, name).is_ok() {
            return Err(ValueError::KnownField { class: self.class.name, field: name.to_owned() });
        }
        let before = self.members.len();
        self.members.retain(|(k, _)| k != name);
        Ok(self.members.len() != before)
    }

    /// An embedded object field, or an input stored as a table, to edit. An absent field is first stored as its
    /// default, so the engine reads the same until a member changes; an input stored bare is refused (set a value).
    pub fn object(&mut self, name: &str) -> Result<ObjectMut<'_>, ValueError> {
        let (owner, field) = lookup(self.class, name)?;
        let c = class_of(field.ty).ok_or(ValueError::WrongType { field: field.name, ty: field.ty, wanted: "class or input" })?;
        if self.depth + 1 >= MAX_DEPTH {
            return Err(ValueError::TooDeep);
        }
        if !self.members.iter().any(|(k, _)| k == name) {
            let seed = match default_in(self.given, owner, field) {
                Some((n, _)) if matches!(n.value, Val::Object(_)) => n,
                _ => return Err(ValueError::UnknownDefault { class: owner.name, field: field.name }),
            };
            self.members.push((name.to_owned(), seed));
        }
        let (version, depth, behavior, given) = (self.version, self.depth + 1, self.behavior, given_inside(self.given, field));
        let node = self.members.iter_mut().find(|(k, _)| k == name).map(|(_, n)| n).ok_or_else(|| ValueError::NotAnObject(name.to_owned()))?;
        let Val::Object(m) = &mut node.value else { return Err(ValueError::NotAnObject(name.to_owned())) };
        Ok(ObjectMut { class: class_for(c, m)?, members: m, version, depth, behavior, given })
    }

    /// One object of a list field to edit.
    pub fn item(&mut self, name: &str, index: usize) -> Result<ObjectMut<'_>, ValueError> {
        let (_, field) = lookup(self.class, name)?;
        let c = match field.ty {
            Type::Vec(inner) => object_class(*inner),
            _ => None,
        }
        .ok_or(ValueError::WrongType { field: field.name, ty: field.ty, wanted: "list of objects" })?;
        let (version, depth, behavior) = (self.version, self.depth + 2, self.behavior);
        let missing = || ValueError::NotAnObject(format!("{name}[{index}]"));
        let node = self.members.iter_mut().find(|(k, _)| k == name).map(|(_, n)| n).ok_or_else(missing)?;
        let m = match &mut node.value {
            Val::Array(a) => match a.get_mut(index).map(|n| &mut n.value) {
                Some(Val::Object(m)) => m,
                _ => return Err(missing()),
            },
            Val::Typed(t) => match t.items.get_mut(index) {
                Some(Val::Object(m)) => m,
                _ => return Err(missing()),
            },
            _ => return Err(missing()),
        };
        Ok(ObjectMut { class: class_for(c, m)?, members: m, version, depth, behavior, given: &[] })
    }

    /// The class a list field declares for its items; the function lists have their own calls.
    fn item_class(&self, name: &str) -> Result<(&'static Field, &'static str), ValueError> {
        let (_, field) = lookup(self.class, name)?;
        if let Some(list) = edit::function_list(self.class, name, field.ty) {
            return Err(ValueError::FunctionList(list));
        }
        match field.ty {
            Type::Vec(inner) => object_class(*inner).map(|c| (field, c)),
            _ => None,
        }
        .ok_or(ValueError::WrongType { field: field.name, ty: field.ty, wanted: "list of objects" })
    }

    fn list_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.members.iter_mut().find(|(k, _)| k == name).map(|(_, n)| n)
    }

    /// Adds an object with no field stored to a list field at `at` (the end when past it) and returns it to edit: one more
    /// texture layer, for example.
    pub fn add_item(&mut self, name: &str, at: usize) -> Result<ObjectMut<'_>, ValueError> {
        let (_, declared) = self.item_class(name)?;
        let at = self.insert_item(name, at, &Part::of_class(declared, Node::new(s2_kv3::WireType::Object, Val::Object(Members::new())))?)?;
        self.item(name, at)
    }

    /// Adds an object taken from this or another file to a list field at `at` (the end when past it) and returns its
    /// position. Refuses one of another class, one with a value the engine would refuse or misread, and one that means
    /// something else in this system's behavior version than where it was taken from.
    pub fn insert_item(&mut self, name: &str, at: usize, part: &Part) -> Result<usize, ValueError> {
        let (_, declared) = self.item_class(name)?;
        if !schema().derives_from(part.class().name, declared) {
            return Err(ValueError::WrongClass { class: part.class().name, wanted: declared });
        }
        let node = edit::fits(part, declared, self.depth + 1, self.behavior, self.version)?;
        if self.list_mut(name).is_none() {
            self.members.push((name.to_owned(), Node::new(s2_kv3::WireType::Array, Val::Array(Vec::new()))));
        }
        self.list_mut(name).and_then(|l| list::insert(l, at, node)).ok_or_else(|| ValueError::NotAnObject(name.to_owned()))
    }

    /// Removes an object of a list field.
    pub fn remove_item(&mut self, name: &str, index: usize) -> Result<(), ValueError> {
        let (field, _) = self.item_class(name)?;
        match self.list_mut(name).is_some_and(|l| list::remove(l, index)) {
            true => Ok(()),
            false => Err(ValueError::NoItem { field: field.name, index }),
        }
    }

    /// Moves an object of a list field so that it ends at `to` (the end when past it) and returns its position.
    pub fn move_item(&mut self, name: &str, from: usize, to: usize) -> Result<usize, ValueError> {
        let (field, _) = self.item_class(name)?;
        self.list_mut(name).and_then(|l| list::shift(l, from, to)).ok_or(ValueError::NoItem { field: field.name, index: from })
    }
}
