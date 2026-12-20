//! Typed access to a file's definition and functions, and adding and removing functions.

use s2_kv3::{Node, Typed, Val, Value as Kv, WireType};

use super::kv::{build, Members};
use super::{ObjectMut, ObjectRef, ValueError};
use crate::schema::{schema, Class};
use crate::view::{member, DEFINITION_CLASS};
use crate::{Format, Function, List, ParticleFile, System};

fn definition_class() -> Result<&'static Class, ValueError> {
    schema().class(DEFINITION_CLASS).ok_or_else(|| ValueError::UnknownClass(DEFINITION_CLASS.to_owned()))
}

/// The typed view reads values as the engine does, which holds only for a tree in the current format.
fn current(format: Format) -> Result<(), ValueError> {
    if format.is_current() {
        Ok(())
    } else {
        Err(ValueError::NotCurrent(format))
    }
}

impl<'a> Function<'a> {
    /// The function as an instance of its schema class; an error when the class is unknown or the file is not in the
    /// current format (upgrade it first).
    pub fn typed(&self) -> Result<ObjectRef<'a>, ValueError> {
        current(self.format())?;
        let class = schema().class(self.class()).ok_or_else(|| ValueError::UnknownClass(self.class().to_owned()))?;
        Ok(ObjectRef::new(class, self.members()))
    }
}

impl<'a> System<'a> {
    /// The definition as an instance of `CParticleSystemDefinition`; an error when the file is not in the current
    /// format (upgrade it first).
    pub fn typed(&self) -> Result<ObjectRef<'a>, ValueError> {
        current(self.format())?;
        Ok(ObjectRef::new(definition_class()?, self.raw_members()))
    }
}

/// The class a list may hold, checked against the behavior version as `sub_1800AC230` does on load.
fn admit(class: &str, list: List, behavior: i64) -> Result<&'static Class, ValueError> {
    let c = schema().class(class).filter(|c| c.is_function()).ok_or_else(|| ValueError::UnknownClass(class.to_owned()))?;
    if c.list != Some(list) {
        return Err(ValueError::WrongList { class: class.to_owned(), list });
    }
    let below = c.min_version.is_some_and(|min| behavior < i64::from(min));
    let above = c.max_version.is_some_and(|max| behavior > i64::from(max));
    if below || above {
        return Err(ValueError::VersionGate { class: c.name, version: behavior });
    }
    Ok(c)
}

fn list_item(node: &mut Node, index: usize) -> Option<&mut Members> {
    match &mut node.value {
        Val::Array(a) => match &mut a.get_mut(index)?.value {
            Val::Object(m) => Some(m),
            _ => None,
        },
        Val::Typed(t) => match t.items.get_mut(index)? {
            Val::Object(m) => Some(m),
            _ => None,
        },
        _ => None,
    }
}

/// Typed arrays hold one to 255 items as type 24 and more as type 10; an empty one is a plain array.
fn settle(node: &mut Node) {
    if let Val::Typed(t) = &node.value {
        if t.items.is_empty() {
            *node = Node::new(WireType::Array, Val::Array(Vec::new()));
            return;
        }
        let big = t.items.len() > 255;
        if big && node.ty == WireType::ArrayTypedByteLength {
            node.ty = WireType::ArrayTyped;
        } else if !big && node.ty == WireType::ArrayTyped {
            node.ty = WireType::ArrayTypedByteLength;
        }
    }
}

impl ParticleFile {
    /// The definition to edit; its function lists are changed with [`ParticleFile::insert_function`] and
    /// [`ParticleFile::remove_function`].
    pub fn definition_mut(&mut self) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let class = definition_class()?;
        let version = self.kv3_version();
        let Val::Object(m) = &mut self.document_mut().root.value else { return Err(ValueError::NotAnObject(DEFINITION_CLASS.to_owned())) };
        Ok(ObjectMut::new(class, m, version, 0))
    }

    /// A function to edit, by its position in the list (nulls counted).
    pub fn function_mut(&mut self, list: List, index: usize) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let version = self.kv3_version();
        let missing = ValueError::NoFunction { list, index };
        let Val::Object(root) = &mut self.document_mut().root.value else { return Err(missing) };
        let node = root.iter_mut().find(|(k, _)| k == list.key()).map(|(_, n)| n).ok_or(missing.clone())?;
        let m = list_item(node, index).ok_or(missing)?;
        let name = m.iter().find(|(k, _)| k == "_class").and_then(|(_, n)| match &n.value {
            Val::String(s) => Some(s.clone()),
            _ => None,
        });
        let class = name.as_deref().and_then(|n| schema().class(n)).ok_or_else(|| ValueError::UnknownClass(name.unwrap_or_default()))?;
        Ok(ObjectMut::new(class, m, version, 2))
    }

    /// Adds a function of a class at `index` (the end when past it) and returns it to edit. Refuses a class the
    /// engine does not know, one of another list, and one the definition's behavior version drops on load.
    pub fn insert_function(&mut self, list: List, index: usize, class: &str) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let behavior = self.system().behavior_version();
        let c = admit(class, list, behavior)?;
        let version = self.kv3_version();
        let item = build(&Kv::Object(vec![("_class".to_owned(), Kv::String(c.name.to_owned()))]), version)?;
        let Val::Object(root) = &mut self.document_mut().root.value else { return Err(ValueError::NotAnObject(DEFINITION_CLASS.to_owned())) };
        if member(root, list.key()).is_none() {
            root.push((list.key().to_owned(), Node::new(WireType::Array, Val::Array(Vec::new()))));
        }
        let node = root.iter_mut().find(|(k, _)| k == list.key()).map(|(_, n)| n).ok_or(ValueError::NoFunction { list, index })?;
        let at = match &mut node.value {
            Val::Typed(t) if t.elem == WireType::Object && t.flag.is_none() => {
                let at = index.min(t.items.len());
                t.items.insert(at, item.value);
                at
            }
            Val::Typed(t) => {
                // Nulls only: becomes a plain array.
                let mut nodes: Vec<Node> = t.items.drain(..).map(|v| Node { ty: t.elem, flag: t.flag, value: v }).collect();
                let at = index.min(nodes.len());
                nodes.insert(at, item);
                *node = Node::new(WireType::Array, Val::Array(nodes));
                at
            }
            Val::Array(a) if a.is_empty() => {
                *node = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: WireType::Object, flag: None, items: vec![item.value] }));
                0
            }
            Val::Array(a) => {
                let at = index.min(a.len());
                a.insert(at, item);
                at
            }
            _ => return Err(ValueError::NotAnObject(list.key().to_owned())),
        };
        settle(node);
        let m = list_item(node, at).ok_or(ValueError::NoFunction { list, index: at })?;
        Ok(ObjectMut::new(c, m, version, 2))
    }

    /// Removes the entry at `index` (a function or a null).
    pub fn remove_function(&mut self, list: List, index: usize) -> Result<(), ValueError> {
        current(self.format())?;
        let missing = ValueError::NoFunction { list, index };
        let Val::Object(root) = &mut self.document_mut().root.value else { return Err(missing) };
        let node = root.iter_mut().find(|(k, _)| k == list.key()).map(|(_, n)| n).ok_or(missing.clone())?;
        match &mut node.value {
            Val::Array(a) if index < a.len() => {
                a.remove(index);
            }
            Val::Typed(t) if index < t.items.len() => {
                t.items.remove(index);
            }
            _ => return Err(missing),
        }
        settle(node);
        Ok(())
    }
}
