//! A function, a child or a list item taken out of a file, to put into another.

use s2_kv3::{Compression, Document, Header, Node, Val, Version, WireType};

use super::{ObjectRef, ValueError};
use crate::view::{member, Child};
use crate::{convert, Error, Format, Function};

/// An object of a tree in the current format, exactly as stored: with keys the engine never reads and in the forms of the
/// KV3 version it comes from, which change to those of the file it is put into.
#[derive(Debug, Clone, PartialEq)]
pub struct Part(Node);

impl Part {
    /// A node made by hand; what it holds is checked when it is put into a file.
    pub fn from_node(node: Node) -> Result<Part, ValueError> {
        match node.value {
            Val::Object(_) if node.ty == WireType::Object => Ok(Part(node)),
            _ => Err(ValueError::NotAnObject("the part".to_owned())),
        }
    }

    pub fn node(&self) -> &Node {
        &self.0
    }

    /// The stored `_class`; functions have one, children and most list items do not.
    pub fn class(&self) -> Option<&str> {
        match self.members() {
            Some(m) => member(m, "_class").and_then(|n| match &n.value {
                Val::String(s) => Some(s.as_str()),
                _ => None,
            }),
            None => None,
        }
    }

    pub(super) fn members(&self) -> Option<&[(String, Node)]> {
        match &self.0.value {
            Val::Object(m) => Some(m),
            _ => None,
        }
    }

    /// The part alone as a KV3 block, to keep outside a file; its format GUID is the particle format.
    pub fn to_bytes(&self) -> crate::Result<Vec<u8>> {
        let format = Format::CURRENT.guid().ok_or(Error::Unconvertible(Format::CURRENT))?;
        let header = Header { version: Version::V5, format, compression: Compression::None, dict_id: 0 };
        Ok(Document::new(header, self.0.clone().into_version(Version::V5)).encode()?)
    }

    /// Reads what [`Part::to_bytes`] wrote; one kept in an older format is converted as a file is.
    pub fn from_bytes(bytes: &[u8]) -> crate::Result<Part> {
        let doc = s2_kv3::decode(bytes)?;
        let mut root = doc.root;
        convert::upgrade(&mut root, Format::of(doc.header.format), doc.header.version)?;
        match root.value {
            Val::Object(_) => Ok(Part(root)),
            _ => Err(Error::RootNotObject(root.ty)),
        }
    }

    fn of(members: &[(String, Node)]) -> Part {
        Part(Node::new(WireType::Object, Val::Object(members.to_vec())))
    }
}

impl Function<'_> {
    /// The function as a part of its own; an error when the file is not in the current format (upgrade it first).
    pub fn part(&self) -> Result<Part, ValueError> {
        super::edit::current(self.format())?;
        Ok(Part::of(self.members()))
    }
}

impl Child<'_> {
    pub fn part(&self) -> Part {
        Part::of(self.members())
    }
}

impl ObjectRef<'_> {
    pub fn part(&self) -> Part {
        Part::of(self.members())
    }
}
