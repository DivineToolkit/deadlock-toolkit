//! Small readers over KV3 nodes, and mutable access by path.

use s2_kv3::{Node, NodeRef, Path, Seg, Val};

/// The first member with this key, as a KV3 table lookup finds it.
pub(crate) fn member<'a>(n: NodeRef<'a>, key: &str) -> Option<NodeRef<'a>> {
    n.members().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// The text of a string node, borrowed from the document.
pub(crate) fn str_of(n: NodeRef<'_>) -> Option<&str> {
    match n.value {
        Val::String(s) => Some(s),
        _ => None,
    }
}

pub(crate) fn root(doc: &s2_kv3::Document) -> NodeRef<'_> {
    NodeRef { ty: doc.root.ty, flag: doc.root.flag, value: &doc.root.value }
}

pub(crate) fn is_array(n: NodeRef<'_>) -> bool {
    matches!(n.value, Val::Array(_) | Val::Typed(_))
}

pub(crate) fn is_object(n: NodeRef<'_>) -> bool {
    matches!(n.value, Val::Object(_))
}

/// A whole number of any width; doubles give `None`.
pub(crate) fn int(n: NodeRef<'_>) -> Option<i64> {
    match n.value {
        Val::Double(_) | Val::Float(_) => None,
        _ => n.as_i64().or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok())),
    }
}

pub(crate) fn uint(n: NodeRef<'_>) -> Option<u64> {
    n.as_u64()
}

pub(crate) fn float(n: NodeRef<'_>) -> Option<f32> {
    n.as_f64().map(|f| f as f32)
}

/// `N` floats from an array node.
pub(crate) fn floats<const N: usize>(n: NodeRef<'_>) -> Option<[f32; N]> {
    let mut out = [0.0; N];
    let mut items = n.items();
    for slot in &mut out {
        *slot = float(items.next()?)?;
    }
    items.next().is_none().then_some(out)
}

/// The node at `path` for writing, through objects and plain arrays only.
pub(crate) fn node_mut<'a>(mut n: &'a mut Node, path: &Path) -> Option<&'a mut Node> {
    for seg in path.segs() {
        n = match (seg, &mut n.value) {
            (Seg::Key(k), Val::Object(m)) => m.iter_mut().find(|(key, _)| key == k).map(|(_, v)| v)?,
            (Seg::Index(i), Val::Array(a)) => a.get_mut(*i)?,
            _ => return None,
        };
    }
    Some(n)
}

/// About the heap a decoded document holds: nodes, values, keys and text.
pub(crate) fn heap(doc: &s2_kv3::Document) -> u64 {
    let strings: u64 = doc.strings.iter().map(|s| s.len() as u64 + 24).sum();
    strings + node_heap(&doc.root)
}

fn node_heap(n: &Node) -> u64 {
    std::mem::size_of::<Node>() as u64 + val_heap(&n.value)
}

fn val_heap(v: &Val) -> u64 {
    match v {
        Val::String(s) => s.len() as u64,
        Val::Array(a) => a.iter().map(node_heap).sum(),
        Val::Object(m) => m.iter().map(|(k, n)| k.len() as u64 + 24 + node_heap(n)).sum(),
        Val::Typed(t) => t.items.iter().map(|i| std::mem::size_of::<Val>() as u64 + val_heap(i)).sum(),
        Val::Blob(b) => b.len() as u64,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use s2_kv3::{Typed, WireType};

    fn obj(m: Vec<(&str, Node)>) -> Node {
        Node::new(WireType::Object, Val::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
    }

    #[test]
    fn reads_numbers_and_vectors() {
        let v = Node::new(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Float, flag: None, items: vec![Val::Float(1.0), Val::Float(2.5)] }));
        let r = NodeRef { ty: v.ty, flag: v.flag, value: &v.value };
        assert_eq!(floats::<2>(r), Some([1.0, 2.5]));
        assert_eq!(floats::<3>(r), None);
        assert_eq!(floats::<1>(r), None);
        let one = Node::new(WireType::Int64One, Val::None);
        assert_eq!(int(NodeRef { ty: one.ty, flag: None, value: &one.value }), Some(1));
        let big = Node::new(WireType::UInt64, Val::UInt(u64::MAX));
        assert_eq!(int(NodeRef { ty: big.ty, flag: None, value: &big.value }), None);
        let d = Node::new(WireType::Double, Val::Double(2.0));
        assert_eq!(int(NodeRef { ty: d.ty, flag: None, value: &d.value }), None);
    }

    #[test]
    fn first_member_wins_and_paths_reach_nodes() {
        let one = Node::new(WireType::Int32, Val::Int(1));
        let two = Node::new(WireType::Int32, Val::Int(2));
        let list = Node::new(WireType::Array, Val::Array(vec![obj(vec![("a", one.clone()), ("a", two)])]));
        let mut doc = obj(vec![("l", list)]);
        let r = NodeRef { ty: doc.ty, flag: None, value: &doc.value };
        let item = member(r, "l").and_then(|l| l.items().next()).unwrap();
        assert_eq!(member(item, "a").and_then(int), Some(1));
        assert_eq!(node_mut(&mut doc, &"l[0].a".parse().unwrap()), Some(&mut one.clone()));
        assert!(node_mut(&mut doc, &"l[1]".parse().unwrap()).is_none());
        assert!(node_mut(&mut doc, &"x".parse().unwrap()).is_none());
    }
}
