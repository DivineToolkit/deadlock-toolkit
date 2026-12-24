//! A function, a child or a list item taken out of a file, to put into another.

use s2_kv3::{Compression, Document, Header, Node, Val, Version, WireType};

use super::kv::{self, node_ref, Members};
use super::{ObjectRef, ValueError};
use crate::schema::{schema, Class};
use crate::view::{member, Child, Origin, CHILD_CLASS};
use crate::{convert, Error, Format, Function};

/// An object of a tree in the current format, exactly as stored: with keys the engine never reads and in the forms of the
/// KV3 version it comes from, which change to those of the file it is put into. It knows its class, also when that is not
/// stored with it (children and most list items have no `_class`), the behavior version of the system it was in, and for an
/// initializer below version 6 whether it was one of those the engine skips when they set nothing new.
#[derive(Debug, Clone)]
pub struct Part {
    class: &'static Class,
    node: Node,
    origin: Origin,
}

impl PartialEq for Part {
    fn eq(&self, other: &Part) -> bool {
        self.class.name == other.class.name && self.node == other.node && self.origin == other.origin
    }
}

/// The members of a part kept outside a file.
const CLASS: &str = "class";
const PART: &str = "part";
const SKIPS: &str = "skips";
const BEHAVIOR: &str = "behavior_version";

fn known(class: &str) -> Result<&'static Class, ValueError> {
    schema().class(class).ok_or_else(|| ValueError::UnknownClass(class.to_owned()))
}

fn stored_class(node: &Node) -> Option<&str> {
    match &node.value {
        Val::Object(m) => member(m, "_class").and_then(|n| kv::text(node_ref(n))),
        _ => None,
    }
}

impl Part {
    /// A function made by hand, by its stored `_class`; what else it holds is checked when it is put into a file.
    pub fn from_node(node: Node) -> Result<Part, ValueError> {
        let class = known(stored_class(&node).unwrap_or_default());
        Part::new(class, node)
    }

    /// An object of a class made by hand; one with a stored `_class` must have the same.
    pub fn of_class(class: &str, node: Node) -> Result<Part, ValueError> {
        let class = known(class)?;
        match stored_class(&node) {
            Some(stored) if stored != class.name => Err(ValueError::WrongClass { class: known(stored)?.name, wanted: class.name }),
            _ => Part::new(Ok(class), node),
        }
    }

    fn new(class: Result<&'static Class, ValueError>, node: Node) -> Result<Part, ValueError> {
        match node.value {
            Val::Object(_) if node.ty == WireType::Object => Ok(Part { class: class?, node, origin: Origin::default() }),
            _ => Err(ValueError::NotAnObject("the part".to_owned())),
        }
    }

    pub fn node(&self) -> &Node {
        &self.node
    }

    pub fn class(&self) -> &'static Class {
        self.class
    }

    pub(super) fn origin(&self) -> Origin {
        self.origin
    }

    pub(super) fn members(&self) -> &[(String, Node)] {
        match &self.node.value {
            Val::Object(m) => m,
            _ => &[],
        }
    }

    /// The object for a list declared to hold `declared`: one of another class says which.
    pub(super) fn stored_as(&self, declared: &str, version: Version) -> Node {
        let mut node = self.node.clone().into_version(version);
        if let (Val::Object(m), None, true) = (&mut node.value, stored_class(&self.node), self.class.name != declared) {
            m.insert(0, ("_class".to_owned(), Node::new(WireType::String, Val::String(self.class.name.to_owned()))));
        }
        node
    }

    /// The part and its class as a KV3 block, to keep outside a file; its format GUID is the particle format.
    pub fn to_bytes(&self) -> crate::Result<Vec<u8>> {
        let format = Format::CURRENT.guid().ok_or(Error::Unconvertible(Format::CURRENT))?;
        let header = Header { version: Version::V5, format, compression: Compression::None, dict_id: 0 };
        let class = Node::new(WireType::String, Val::String(self.class.name.to_owned()));
        let mut members = vec![(CLASS.to_owned(), class), (PART.to_owned(), self.node.clone())];
        if let Some(behavior) = self.origin.behavior {
            members.push((BEHAVIOR.to_owned(), Node::new(WireType::Int64, Val::Int(behavior))));
        }
        if let Some(skips) = self.origin.skips {
            members.push((SKIPS.to_owned(), Node::new(if skips { WireType::True } else { WireType::False }, Val::None)));
        }
        Ok(Document::new(header, Node::new(WireType::Object, Val::Object(members)).into_version(Version::V5)).encode()?)
    }

    /// Reads what [`Part::to_bytes`] wrote; one kept in an older format is converted as a file is.
    pub fn from_bytes(bytes: &[u8]) -> crate::Result<Part> {
        let doc = s2_kv3::decode(bytes)?;
        let Val::Object(mut kept) = doc.root.value else { return Err(Error::RootNotObject(doc.root.ty)) };
        let class = member(&kept, CLASS).and_then(|n| kv::text(node_ref(n))).map(str::to_owned).ok_or(Error::NotAPart("it names no class"))?;
        let of = |k: &str| member(&kept, k).map(node_ref);
        let origin = Origin { behavior: of(BEHAVIOR).and_then(|n| n.as_i64()), skips: of(SKIPS).and_then(|n| n.as_bool()) };
        let at = kept.iter().position(|(k, _)| k == PART).ok_or(Error::NotAPart("it holds no object"))?;
        let mut node = kept.swap_remove(at).1;
        // A conversion may give a function another class.
        let own = stored_class(&node) == Some(&class);
        convert::upgrade(&mut node, Format::of(doc.header.format), doc.header.version)?;
        let part = if own { Part::from_node(node) } else { Part::of_class(&class, node) };
        part.map(|p| Part { origin, ..p }).map_err(|e| match e {
            ValueError::UnknownClass(_) => Error::NotAPart("its class is not one the engine knows"),
            ValueError::WrongClass { .. } => Error::NotAPart("it names two classes"),
            _ => Error::NotAPart("it holds no object"),
        })
    }

    fn of(class: &'static Class, members: &[(String, Node)], origin: Origin) -> Part {
        Part { class, node: Node::new(WireType::Object, Val::Object(Members::from(members))), origin }
    }
}

impl Function<'_> {
    /// The function as a part of its own; an error when the class is unknown or the file is not in the current format
    /// (upgrade it first).
    pub fn part(&self) -> Result<Part, ValueError> {
        Ok(self.typed()?.part())
    }
}

impl Child<'_> {
    /// The entry as a part of its own; an error when the file is not in the current format (upgrade it first).
    pub fn part(&self) -> Result<Part, ValueError> {
        super::edit::current(self.format())?;
        Ok(Part::of(known(CHILD_CLASS)?, self.members(), Origin::default()))
    }
}

impl ObjectRef<'_> {
    pub fn part(&self) -> Part {
        Part::of(self.class(), self.members(), self.origin())
    }
}
