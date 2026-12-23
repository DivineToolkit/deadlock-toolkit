//! Moving nodes between KV3 versions: the forms only one of them has.

use crate::edit::is_numeric;
use crate::read::MAX_DEPTH;
use crate::types::{Node, Val, Version, WireType};

impl Node {
    /// The same values in the forms a document of `version` can hold. For v4, packed number arrays become typed arrays
    /// with a byte length and the unsigned constants plain `UInt32`; for v5, number arrays are packed, as its saver
    /// writes them. A tree nested past [`MAX_DEPTH`], which no document holds, is left as it is below that.
    pub fn into_version(mut self, version: Version) -> Node {
        node(&mut self, version, 0);
        self
    }
}

fn node(n: &mut Node, version: Version, depth: usize) {
    if version == Version::V4 && matches!(n.ty, WireType::UInt32Zero | WireType::UInt32One) {
        n.value = plain_uint(n.ty);
        n.ty = WireType::UInt32;
    }
    n.ty = container(n.ty, &mut n.value, version, depth);
}

fn plain_uint(ty: WireType) -> Val {
    Val::UInt(u64::from(ty == WireType::UInt32One))
}

/// Converts what a container holds and returns the type it is stored as; any other value keeps its type.
fn container(ty: WireType, v: &mut Val, version: Version, depth: usize) -> WireType {
    if depth > MAX_DEPTH {
        return ty;
    }
    match v {
        Val::Array(a) => a.iter_mut().for_each(|n| node(n, version, depth + 1)),
        Val::Object(m) => m.iter_mut().for_each(|(_, n)| node(n, version, depth + 1)),
        Val::Typed(t) => {
            if version == Version::V4 && matches!(t.elem, WireType::UInt32Zero | WireType::UInt32One) {
                t.items.iter_mut().for_each(|i| *i = plain_uint(t.elem));
                t.elem = WireType::UInt32;
            }
            let types: Vec<WireType> = t.items.iter_mut().map(|i| container(t.elem, i, version, depth + 1)).collect();
            // The items share one type; where they would not, the old one is as good in v5.
            match types.first() {
                Some(first) if types.iter().all(|x| x == first) => t.elem = *first,
                _ => {}
            }
            return match (version, ty) {
                (Version::V4, WireType::ArrayTypedAux) => WireType::ArrayTypedByteLength,
                (Version::V5, WireType::ArrayTypedByteLength) if is_numeric(t.elem) => WireType::ArrayTypedAux,
                _ => ty,
            };
        }
        _ => {}
    }
    ty
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::same_values;
    use crate::types::{Compression, Document, Guid, Header, Typed};

    fn typed(elem: WireType, items: Vec<Val>) -> Val {
        Val::Typed(Typed { elem, flag: None, items })
    }

    fn encodes(root: &Node, version: Version) -> bool {
        let header = Header { version, format: Guid::GENERIC, compression: Compression::None, dict_id: 0 };
        let doc = Document::new(header, root.clone());
        doc.encode().is_ok_and(|b| crate::decode(&b).is_ok_and(|d| d.root == *root))
    }

    #[test]
    fn every_form_only_v5_has_moves_to_v4_and_back() {
        use WireType as T;
        let aux = |v: Vec<i64>| typed(T::Int32, v.into_iter().map(Val::Int).collect());
        let root = Node::new(
            T::Object,
            Val::Object(vec![
                ("zero".into(), Node::new(T::UInt32Zero, Val::None)),
                ("one".into(), Node::new(T::UInt32One, Val::None)),
                ("nums".into(), Node::new(T::ArrayTypedAux, aux(vec![1, 2, 3]))),
                ("ones".into(), Node::new(T::ArrayTypedAux, typed(T::UInt32One, vec![Val::None; 2]))),
                ("nested".into(), Node::new(T::ArrayTypedByteLength, typed(T::ArrayTypedAux, vec![aux(vec![1]), aux(vec![2, 3])]))),
                (
                    "objects".into(),
                    Node::new(T::ArrayTypedByteLength, typed(T::Object, vec![Val::Object(vec![("n".into(), Node::new(T::ArrayTypedAux, aux(vec![7])))])])),
                ),
                ("plain".into(), Node::new(T::Array, Val::Array(vec![Node::new(T::UInt32One, Val::None), Node::new(T::Null, Val::None)]))),
            ]),
        );
        assert!(encodes(&root, Version::V5) && !encodes(&root, Version::V4));
        let old = root.clone().into_version(Version::V4);
        assert!(encodes(&old, Version::V4) && same_values(&root, &old));
        let new = old.into_version(Version::V5);
        assert!(encodes(&new, Version::V5) && same_values(&root, &new));
        let Val::Object(m) = &new.value else { panic!() };
        assert_eq!((m[2].1.ty, &m[4].1, &m[5].1), (T::ArrayTypedAux, &root_member(&root, 4), &root_member(&root, 5)));
        // A tree already in the version is left as it is.
        assert_eq!(root.clone().into_version(Version::V5), root);
    }

    fn root_member(root: &Node, i: usize) -> Node {
        match &root.value {
            Val::Object(m) => m[i].1.clone(),
            _ => panic!(),
        }
    }
}
