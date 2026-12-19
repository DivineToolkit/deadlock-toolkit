//! Walking every scalar of a document with its path.

use crate::edit::NodeRef;
use crate::error::EditError;
use crate::path::{Path, Seg};
use crate::read::MAX_DEPTH;
use crate::types::{Document, Flag, Node, Typed, Val, WireType};

enum Kind<'a> {
    Array(&'a [Node]),
    Object(&'a [(String, Node)]),
    Typed(&'a Typed),
}

// One container being walked and the index of its next child.
struct Frame<'a> {
    kind: Kind<'a>,
    next: usize,
}

type Child<'a> = (Seg, WireType, Option<Flag>, &'a Val);

impl<'a> Frame<'a> {
    fn child(&self) -> Option<Child<'a>> {
        let i = self.next;
        match &self.kind {
            Kind::Array(a) => a.get(i).map(|n| (Seg::Index(i), n.ty, n.flag, &n.value)),
            Kind::Object(m) => m.get(i).map(|(k, n)| (Seg::Key(k.clone()), n.ty, n.flag, &n.value)),
            Kind::Typed(t) => t.items.get(i).map(|v| (Seg::Index(i), t.elem, t.flag, v)),
        }
    }
}

/// Every scalar leaf under a node in document order, found with an explicit stack; containers deeper than `MAX_DEPTH` are not entered.
pub struct Leaves<'a> {
    start: Option<(WireType, Option<Flag>, &'a Val)>,
    stack: Vec<Frame<'a>>,
    path: Vec<Seg>,
    base: usize,
}

impl<'a> Iterator for Leaves<'a> {
    type Item = (Path, NodeRef<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (ty, flag, value) = match self.start.take() {
                Some(root) => root,
                None => {
                    let frame = self.stack.last_mut()?;
                    let Some((seg, ty, flag, value)) = frame.child() else {
                        self.stack.pop();
                        continue;
                    };
                    frame.next += 1;
                    self.path.truncate(self.base + self.stack.len() - 1);
                    self.path.push(seg);
                    (ty, flag, value)
                }
            };
            let kind = match value {
                Val::Array(a) => Kind::Array(a),
                Val::Object(m) => Kind::Object(m),
                Val::Typed(t) => Kind::Typed(t),
                _ => return Some((Path(self.path.clone()), NodeRef { ty, flag, value })),
            };
            if self.base + self.stack.len() < MAX_DEPTH {
                self.stack.push(Frame { kind, next: 0 });
            }
        }
    }
}

impl Document {
    /// Every scalar leaf of the document with its path, in the order `to_value` lists them.
    pub fn leaves(&self) -> Leaves<'_> {
        Leaves { start: Some((self.root.ty, self.root.flag, &self.root.value)), stack: Vec::new(), path: Vec::new(), base: 0 }
    }

    /// The leaves under `path` (the node itself when it is a scalar), with full paths.
    pub fn leaves_at(&self, path: &Path) -> Result<Leaves<'_>, EditError> {
        let r = self.get(path).ok_or_else(|| EditError::NotFound { path: path.clone() })?;
        Ok(Leaves { start: Some((r.ty, r.flag, r.value)), stack: Vec::new(), path: path.segs().to_vec(), base: path.segs().len() })
    }
}
