//! Typed access to a file's definition and functions, and changes to its tree: functions and children added, copied,
//! removed and moved.

use s2_kv3::{Compression, Document, Guid, Header, Node, Val, Value as Kv, Version, WireType};

use super::kv::{self, build, Members};
use super::{list, versions, ObjectMut, ObjectRef, Part, Sides, ValueError};
use crate::schema::{schema, Class, Type};
use crate::validate::first_error;
use crate::view::{member, Origin, CHILD_CLASS, DEFINITION_CLASS, FIRST_OVERRIDE};
use crate::{Format, Function, List, ParticleFile, System};

const CHILDREN: &str = "m_Children";

fn definition_class() -> Result<&'static Class, ValueError> {
    schema().class(DEFINITION_CLASS).ok_or_else(|| ValueError::UnknownClass(DEFINITION_CLASS.to_owned()))
}

/// The typed view reads values as the engine does, which holds only for a tree in the current format.
pub(super) fn current(format: Format) -> Result<(), ValueError> {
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
        Ok(ObjectRef::new(class, self.members()).with_origin(self.origin))
    }
}

impl<'a> System<'a> {
    /// The definition as an instance of `CParticleSystemDefinition`; an error when the file is not in the current
    /// format (upgrade it first).
    pub fn typed(&self) -> Result<ObjectRef<'a>, ValueError> {
        current(self.format())?;
        Ok(ObjectRef::new(definition_class()?, self.raw_members()).with_origin(Origin { behavior: Some(self.behavior_version()), skips: None }))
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

/// The class of a stored function.
fn class_of(m: &Members) -> Result<&'static Class, ValueError> {
    let name = m.iter().find(|(k, _)| k == "_class").and_then(|(_, n)| match &n.value {
        Val::String(s) => Some(s.clone()),
        _ => None,
    });
    name.as_deref().and_then(|n| schema().class(n)).ok_or_else(|| ValueError::UnknownClass(name.unwrap_or_default()))
}

impl ParticleFile {
    /// The definition to edit; its function lists are changed with [`ParticleFile::insert_function`] and
    /// [`ParticleFile::remove_function`].
    pub fn definition_mut(&mut self) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let class = definition_class()?;
        let (version, behavior) = (self.kv3_version(), self.system().behavior_version());
        let Val::Object(m) = &mut self.document_mut().root.value else { return Err(ValueError::NotAnObject(DEFINITION_CLASS.to_owned())) };
        Ok(ObjectMut::new(class, m, version, 0, behavior))
    }

    /// A function to edit, by its position in the list (nulls counted).
    pub fn function_mut(&mut self, list: List, index: usize) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let (version, behavior) = (self.kv3_version(), self.system().behavior_version());
        let missing = ValueError::NoFunction { list, index };
        let Val::Object(root) = &mut self.document_mut().root.value else { return Err(missing) };
        let node = root.iter_mut().find(|(k, _)| k == list.key()).map(|(_, n)| n).ok_or(missing.clone())?;
        let m = list::item(node, index).ok_or(missing)?;
        Ok(ObjectMut::new(class_of(m)?, m, version, 2, behavior))
    }

    /// Adds a function of a class at `index` (the end when past it) and returns it to edit. Refuses a class the
    /// engine does not know, one of another list, and one the definition's behavior version or a GPU system drops on load.
    pub fn insert_function(&mut self, list: List, index: usize, class: &str) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let c = self.admits(class, list)?;
        let item = build(&Kv::Object(vec![("_class".to_owned(), Kv::String(c.name.to_owned()))]), self.kv3_version())?;
        let at = self.insert_into(list, index, item, None)?;
        self.function_mut(list, at)
    }

    /// Adds a function taken from this or another file at `at` (the end when past it), with every value as stored there,
    /// and returns its position. Refuses what [`ParticleFile::insert_function`] refuses, a function a GPU system
    /// drops, one with a value the engine would refuse or misread, and one from a system of another behavior version where
    /// the engine makes something else of it ([`ValueError::VersionMeaning`] says what).
    ///
    /// Below behavior version 6 the engine skips the initializers before `m_nFirstMultipleOverride_BackwardCompat` when they
    /// set nothing new. That position stays between the same functions through every change here, and a part put exactly at
    /// it goes on the side it was taken from (after it when it came from no such system), so a part put back where it was
    /// removed leaves everything as before. That an initializer may be skipped there and not in a newer system is no reason
    /// to refuse it: it depends on its neighbours.
    pub fn insert_part(&mut self, list: List, at: usize, part: &Part) -> Result<usize, ValueError> {
        current(self.format())?;
        self.admits(part.class().name, list)?;
        let node = fits(part, list.base(), 1, self.system().behavior_version(), self.kv3_version())?;
        self.insert_into(list, at, node, part.origin().skips)
    }

    /// The class, unless the engine would drop it from that list of this system.
    fn admits(&self, class: &str, list: List) -> Result<&'static Class, ValueError> {
        let class = admit(class, list, self.system().behavior_version())?;
        let gpu = self.system().get("m_bIsGPUParticleSystem").and_then(|n| n.as_bool()).unwrap_or(false);
        if gpu && !class.gpu && !matches!(list, List::PreEmission | List::Emitters) {
            return Err(ValueError::NotGpu(class.name));
        }
        Ok(class)
    }

    /// Copies the function at `index` of another file's list to `at` (the end when past it) of the same list here and
    /// returns its position; both files must be in the current format. Refuses what [`ParticleFile::insert_part`] refuses.
    pub fn copy_function(&mut self, from: &ParticleFile, list: List, index: usize, at: usize) -> Result<usize, ValueError> {
        self.insert_part(list, at, &from.function_part(list, index)?)
    }

    /// Copies a function to the place after it and returns that place.
    pub fn duplicate_function(&mut self, list: List, index: usize) -> Result<usize, ValueError> {
        self.insert_part(list, index.saturating_add(1), &self.function_part(list, index)?)
    }

    fn function_part(&self, list: List, index: usize) -> Result<Part, ValueError> {
        let entry = self.system().functions(list).get(index).copied();
        entry.and_then(|e| e.function()).ok_or(ValueError::NoFunction { list, index })?.part()
    }

    /// Moves the entry at `from` so that it ends at `to` (the end when past it) and returns its position.
    ///
    /// Only the function moved can get to the other side of the position [`ParticleFile::insert_part`] tells of: by being
    /// put past another function there. Put exactly at the position, it goes back to the side it last had there, or else
    /// keeps its own. So the opposite move undoes this one, as long as the file is not written and read in between: the
    /// file has no room for that side.
    pub fn move_function(&mut self, list: List, from: usize, to: usize) -> Result<usize, ValueError> {
        current(self.format())?;
        let len = self.system().functions(list).len();
        let at = self.list_mut(list).and_then(|n| list::shift(n, from, to)).ok_or(ValueError::NoFunction { list, index: from })?;
        self.keep_sides(list, len, |s| s.shift(from, at))?;
        Ok(at)
    }

    /// Removes the entry at `index` (a function or a null). [`ParticleFile::insert_part`] at `index` with a part taken
    /// before undoes it.
    pub fn remove_function(&mut self, list: List, index: usize) -> Result<(), ValueError> {
        current(self.format())?;
        let len = self.system().functions(list).len();
        if !self.list_mut(list).is_some_and(|n| list::remove(n, index)) {
            return Err(ValueError::NoFunction { list, index });
        }
        self.keep_sides(list, len, |s| s.remove(index))
    }

    fn list_mut(&mut self, list: List) -> Option<&mut Node> {
        match &mut self.document_mut().root.value {
            Val::Object(root) => root.iter_mut().find(|(k, _)| k == list.key()).map(|(_, n)| n),
            _ => None,
        }
    }

    fn insert_into(&mut self, list: List, at: usize, item: Node, before: Option<bool>) -> Result<usize, ValueError> {
        let len = self.system().functions(list).len();
        if let Val::Object(root) = &mut self.document_mut().root.value {
            if member(root, list.key()).is_none() {
                root.push((list.key().to_owned(), Node::new(WireType::Array, Val::Array(Vec::new()))));
            }
        }
        let at = self.list_mut(list).and_then(|n| list::insert(n, at, item)).ok_or_else(|| ValueError::NotAnObject(list.key().to_owned()))?;
        self.keep_sides(list, len, |s| s.insert(at, before))?;
        Ok(at)
    }

    /// Moves the first-override position with a list that had `len` entries before the change.
    fn keep_sides(&mut self, list: List, len: usize, change: impl FnOnce(&mut Sides)) -> Result<(), ValueError> {
        let Some(limit) = self.system().first_override(list) else { return Ok(()) };
        let mut sides = std::mem::take(&mut self.sides).at(limit, len);
        change(&mut sides);
        let new = sides.limit();
        self.sides = sides;
        if new == limit {
            return Ok(());
        }
        let version = self.kv3_version();
        let Val::Object(root) = &mut self.document_mut().root.value else { return Ok(()) };
        let node = kv::build_after(&Kv::Int(new as i64), member(root, FIRST_OVERRIDE), version, |_| true)?;
        kv::put(root, FIRST_OVERRIDE, node);
        Ok(())
    }

    /// An entry of `m_Children` to edit: `m_ChildRef`, `m_flDelay`, `m_bEndCap` and the rest.
    pub fn child_mut(&mut self, index: usize) -> Result<ObjectMut<'_>, ValueError> {
        current(self.format())?;
        let (version, behavior) = (self.kv3_version(), self.system().behavior_version());
        let missing = ValueError::NoItem { field: CHILDREN, index };
        let class = schema().class(CHILD_CLASS).ok_or_else(|| ValueError::UnknownClass(CHILD_CLASS.to_owned()))?;
        let Val::Object(root) = &mut self.document_mut().root.value else { return Err(missing) };
        let node = root.iter_mut().find(|(k, _)| k == CHILDREN).map(|(_, n)| n);
        let m = node.and_then(|n| list::item(n, index)).ok_or(missing)?;
        Ok(ObjectMut::new(class, m, version, 2, behavior))
    }

    /// Adds the system `name` as a child at `at` (the end when past it) and returns the entry to edit. Functions that
    /// name children by position (`m_nFirstChild`) are left as they are, here and in the other changes of children: a
    /// child added last leaves them right.
    pub fn add_child(&mut self, at: usize, name: &str) -> Result<ObjectMut<'_>, ValueError> {
        let mut m = Members::new();
        super::value::set(&mut m, CHILD_CLASS, "m_ChildRef", &super::Value::Resource(name.to_owned()), self.kv3_version())?;
        let at = self.insert_child(at, &Part::of_class(CHILD_CLASS, Node::new(WireType::Object, Val::Object(m)))?)?;
        self.child_mut(at)
    }

    /// Adds a child entry taken from this or another file, as [`ParticleFile::add_child`] does, and returns its position.
    pub fn insert_child(&mut self, at: usize, part: &Part) -> Result<usize, ValueError> {
        self.definition_mut()?.insert_item(CHILDREN, at, part)
    }

    pub fn remove_child(&mut self, index: usize) -> Result<(), ValueError> {
        self.definition_mut()?.remove_item(CHILDREN, index)
    }

    /// Moves a child so that it ends at `to` (the end when past it) and returns its position.
    pub fn move_child(&mut self, from: usize, to: usize) -> Result<usize, ValueError> {
        self.definition_mut()?.move_item(CHILDREN, from, to)
    }
}

/// The node to store for a part in a list of `declared` that is `depth` containers deep in a system of a behavior version,
/// if it can go there.
pub(super) fn fits(part: &Part, declared: &str, depth: usize, behavior: i64, version: Version) -> Result<Node, ValueError> {
    if depth + kv::depth(part.node()) >= s2_kv3::MAX_DEPTH {
        return Err(ValueError::TooDeep);
    }
    let o = ObjectRef::new(part.class(), part.members());
    versions::same_meaning(o, part.origin().behavior.unwrap_or(behavior), behavior)?;
    match first_error(o) {
        Some(p) => return Err(ValueError::Refused(Box::new(p))),
        None => {}
    }
    // One made by hand may hold what no file can.
    let node = part.stored_as(declared, version);
    let header = Header { version, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
    match Document::new(header, node.clone()).encode() {
        Ok(_) => Ok(node),
        Err(e) => Err(ValueError::Unwritable(e.to_string())),
    }
}

/// Whether a field of the definition is one of the seven function lists.
pub(super) fn function_list(class: &Class, field: &str, ty: Type) -> Option<List> {
    List::from_key(field).filter(|_| class.name == DEFINITION_CLASS && matches!(ty, Type::Vec(_)))
}
