//! The items of a stored list, in either array kind.

use s2_kv3::{Node, Typed, Val, WireType};

use super::kv::Members;

pub(super) fn len(node: &Node) -> usize {
    match &node.value {
        Val::Array(a) => a.len(),
        Val::Typed(t) => t.items.len(),
        _ => 0,
    }
}

/// The members of the object at `index`.
pub(super) fn item(node: &mut Node, index: usize) -> Option<&mut Members> {
    let v = match &mut node.value {
        Val::Array(a) => &mut a.get_mut(index)?.value,
        Val::Typed(t) => t.items.get_mut(index)?,
        _ => return None,
    };
    match v {
        Val::Object(m) => Some(m),
        _ => None,
    }
}

/// Puts an object at `at`, the end when past it, and returns where it is; `None` when the node is no list.
pub(super) fn insert(node: &mut Node, at: usize, object: Node) -> Option<usize> {
    let at = at.min(len(node));
    match &mut node.value {
        Val::Typed(t) if t.elem == object.ty && t.flag == object.flag => t.items.insert(at, object.value),
        Val::Typed(t) => {
            // Nulls only: becomes a plain array.
            let mut nodes: Vec<Node> = t.items.drain(..).map(|value| Node { ty: t.elem, flag: t.flag, value }).collect();
            nodes.insert(at, object);
            *node = Node::new(WireType::Array, Val::Array(nodes));
        }
        Val::Array(a) if a.is_empty() => {
            *node = Node::new(WireType::ArrayTypedByteLength, Val::Typed(Typed { elem: object.ty, flag: object.flag, items: vec![object.value] }));
        }
        Val::Array(a) => a.insert(at, object),
        _ => return None,
    }
    settle(node);
    Some(at)
}

/// Whether there was an item at `index`, which is gone now.
pub(super) fn remove(node: &mut Node, index: usize) -> bool {
    match &mut node.value {
        Val::Array(a) if index < a.len() => drop(a.remove(index)),
        Val::Typed(t) if index < t.items.len() => drop(t.items.remove(index)),
        _ => return false,
    }
    settle(node);
    true
}

/// Moves an item so that it ends at `to`, the end when past it, and returns where it is; `None` when there is none.
pub(super) fn shift(node: &mut Node, from: usize, to: usize) -> Option<usize> {
    fn turn<T>(items: &mut [T], from: usize, to: usize) -> Option<usize> {
        let to = to.min(items.len().checked_sub(1)?);
        if from < to {
            items.get_mut(from..=to)?.rotate_left(1);
        } else {
            items.get_mut(to..=from)?.rotate_right(1);
        }
        Some(to)
    }
    match &mut node.value {
        Val::Array(a) => turn(a, from, to),
        Val::Typed(t) => turn(&mut t.items, from, to),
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
