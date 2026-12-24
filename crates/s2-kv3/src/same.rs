//! Comparing trees by the values they hold, whatever way each value is stored.

use std::collections::{HashMap, VecDeque};

use crate::edit::{number, NodeRef, Number};
use crate::path::{Path, Seg};
use crate::read::MAX_DEPTH;
use crate::types::{Node, Val};
use crate::value;

impl<'a> From<&'a Node> for NodeRef<'a> {
    fn from(n: &'a Node) -> Self {
        NodeRef { ty: n.ty, flag: n.flag, value: &n.value }
    }
}

/// Whether two trees hold the same values: numbers are equal when they are the same number in any width or family (NaN
/// equals itself, -0.0 equals 0.0), arrays when their items are, typed or not, and objects when their members are, in
/// any order. Strings must have the same flag, as the engine reads a flagged one differently.
pub fn same_values<'a, 'b>(a: impl Into<NodeRef<'a>>, b: impl Into<NodeRef<'b>>) -> bool {
    first_difference(a, b).is_none()
}

/// Where two trees first hold different values, in the order of `a`, by the rules of [`same_values`]. Arrays of
/// different lengths differ at the array. Trees nested past [`MAX_DEPTH`] count as different there.
pub fn first_difference<'a, 'b>(a: impl Into<NodeRef<'a>>, b: impl Into<NodeRef<'b>>) -> Option<Path> {
    let mut at = Vec::new();
    (!same(a.into(), b.into(), &mut at)).then_some(Path(at))
}

pub(crate) fn same_number(a: Number, b: Number) -> bool {
    let whole = |n: Number| match n {
        Number::Int(i) => Some(i128::from(i)),
        Number::UInt(u) => Some(i128::from(u)),
        // Every double below 2^64 with no fraction converts exactly.
        Number::Double(d) if d.fract() == 0.0 && d.abs() < 1.844_674_407_370_955_2e19 => Some(d as i128),
        Number::Double(_) => None,
    };
    match (a, b) {
        (Number::Double(x), Number::Double(y)) => x == y || (x.is_nan() && y.is_nan()),
        _ => whole(a).is_some() && whole(a) == whole(b),
    }
}

/// Leaves `at` at the difference when it returns false.
fn same(a: NodeRef<'_>, b: NodeRef<'_>, at: &mut Vec<Seg>) -> bool {
    if a.flag != b.flag || at.len() > MAX_DEPTH {
        return false;
    }
    if let (Some(x), Some(y)) = (number(a.ty, a.value), number(b.ty, b.value)) {
        return same_number(x, y);
    }
    match (a.value, b.value) {
        (Val::Array(_) | Val::Typed(_), Val::Array(_) | Val::Typed(_)) => {
            a.len() == b.len() && a.items().zip(b.items()).enumerate().all(|(i, (x, y))| below(Seg::Index(i), x, y, at))
        }
        (Val::Object(x), Val::Object(y)) => {
            // Members with the same name pair up in order; the usual case has both in the same order.
            if x.len() == y.len() && x.iter().zip(y).all(|((k, _), (l, _))| k == l) {
                return x.iter().zip(y).all(|((k, n), (_, m))| below(Seg::Key(k.clone()), n.into(), m.into(), at));
            }
            let mut places: HashMap<&str, VecDeque<usize>> = HashMap::with_capacity(y.len());
            for (i, (l, _)) in y.iter().enumerate() {
                places.entry(l).or_default().push_back(i);
            }
            let mut left: Vec<_> = y.iter().map(Some).collect();
            for (k, n) in x {
                let place = places.get_mut(k.as_str()).and_then(VecDeque::pop_front);
                let Some((_, m)) = place.and_then(|i| left.get_mut(i)).and_then(Option::take) else {
                    at.push(Seg::Key(k.clone()));
                    return false;
                };
                if !below(Seg::Key(k.clone()), n.into(), m.into(), at) {
                    return false;
                }
            }
            match left.into_iter().flatten().next() {
                Some((k, _)) => {
                    at.push(Seg::Key(k.clone()));
                    false
                }
                None => true,
            }
        }
        (Val::Array(_) | Val::Typed(_) | Val::Object(_), _) | (_, Val::Array(_) | Val::Typed(_) | Val::Object(_)) => false,
        _ => value::of(a.ty, a.value) == value::of(b.ty, b.value),
    }
}

fn below(seg: Seg, a: NodeRef<'_>, b: NodeRef<'_>, at: &mut Vec<Seg>) -> bool {
    at.push(seg);
    let same = same(a, b, at);
    if same {
        at.pop();
    }
    same
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{Flag, Typed, WireType};

    fn n(ty: WireType, v: Val) -> Node {
        Node::new(ty, v)
    }

    fn obj(m: Vec<(&str, Node)>) -> Node {
        n(WireType::Object, Val::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()))
    }

    fn int(v: i64) -> Node {
        n(WireType::Int32, Val::Int(v))
    }

    #[test]
    fn numbers_compare_across_every_form() {
        let ones = [
            n(WireType::Int64One, Val::None),
            n(WireType::UInt32One, Val::None),
            n(WireType::DoubleOne, Val::None),
            n(WireType::Int8, Val::Int(1)),
            n(WireType::UInt64, Val::UInt(1)),
            n(WireType::Float, Val::Float(1.0)),
            n(WireType::Double, Val::Double(1.0)),
        ];
        for a in &ones {
            assert!(ones.iter().all(|b| same_values(a, b)));
            assert!(!same_values(a, &int(2)) && !same_values(a, &n(WireType::True, Val::None)));
        }
        let d = |v| n(WireType::Double, Val::Double(v));
        assert!(same_values(&d(f64::NAN), &d(f64::NAN)) && same_values(&d(-0.0), &int(0)) && same_values(&d(f64::INFINITY), &d(f64::INFINITY)));
        assert!(!same_values(&n(WireType::Float, Val::Float(0.1)), &d(0.1)));
        // 2^53 + 1 is not a double; 2^64 is not a `u64`.
        assert!(!same_values(&n(WireType::Int64, Val::Int((1 << 53) + 1)), &d(9_007_199_254_740_992.0)));
        assert!(!same_values(&n(WireType::UInt64, Val::UInt(u64::MAX)), &d(1.844_674_407_370_955_2e19)));
        assert!(!same_values(&d(f64::NAN), &int(0)));
    }

    #[test]
    fn containers_compare_by_content() {
        let plain = n(WireType::Array, Val::Array(vec![int(1), n(WireType::DoubleZero, Val::None)]));
        let typed = n(WireType::ArrayTypedAux, Val::Typed(Typed { elem: WireType::Double, flag: None, items: vec![Val::Double(1.0), Val::Double(0.0)] }));
        assert!(same_values(&plain, &typed));
        assert!(!same_values(&plain, &n(WireType::Array, Val::Array(vec![int(1)]))));
        assert!(!same_values(&n(WireType::Array, Val::Array(vec![])), &obj(vec![])));
        assert!(same_values(&obj(vec![("a", int(1)), ("b", int(2))]), &obj(vec![("b", int(2)), ("a", int(1))])));
        // A name held twice pairs up in order.
        assert!(!same_values(&obj(vec![("a", int(1)), ("a", int(2))]), &obj(vec![("a", int(2)), ("a", int(1))])));
    }

    #[test]
    fn a_difference_names_its_place() {
        let list = |v| obj(vec![("x", int(0)), ("l", n(WireType::Array, Val::Array(vec![obj(vec![("k", int(1))]), obj(vec![("k", int(v))])])))]);
        assert_eq!(first_difference(&list(2), &list(3)).map(|p| p.to_string()).as_deref(), Some("l[1].k"));
        assert_eq!(first_difference(&list(2), &list(2)), None);
        assert_eq!(first_difference(&obj(vec![]), &obj(vec![("new", int(1))])).map(|p| p.to_string()).as_deref(), Some("new"));
        let s = |flag| Node { ty: WireType::String, flag, value: Val::String("a.vtex".into()) };
        assert_eq!(first_difference(&s(None), &s(Some(Flag::Resource))), Some(Path::root()));
    }

    #[test]
    fn members_in_another_order_are_found_at_once() {
        // Compared one by one this takes minutes.
        let many = |order: &mut dyn Iterator<Item = i64>| n(WireType::Object, Val::Object(order.map(|i| (format!("k{i}"), int(i))).collect()));
        let (a, b) = (many(&mut (0..200_000)), many(&mut (0..200_000).rev()));
        assert!(same_values(&a, &b));
        // The first difference is the first in the order of `a`, then the first left over in `b`.
        let at = |a: Vec<(&str, i64)>, b: Vec<(&str, i64)>| {
            let of = |m: Vec<(&str, i64)>| obj(m.into_iter().map(|(k, v)| (k, int(v))).collect());
            first_difference(&of(a), &of(b)).map(|p| p.to_string())
        };
        assert_eq!(at(vec![("a", 1), ("b", 2), ("c", 3)], vec![("c", 4), ("b", 5), ("a", 1)]).as_deref(), Some("b"));
        assert_eq!(at(vec![("a", 1), ("x", 2)], vec![("b", 1), ("a", 1)]).as_deref(), Some("x"));
        assert_eq!(at(vec![("a", 1)], vec![("c", 1), ("a", 1), ("b", 1)]).as_deref(), Some("c"));
        assert_eq!(at(vec![("a", 1), ("b", 1), ("a", 2)], vec![("a", 1), ("a", 2), ("b", 1)]), None);
        assert_eq!(at(vec![("a", 1), ("b", 1), ("a", 2)], vec![("a", 2), ("a", 1), ("b", 1)]).as_deref(), Some("a"));
        assert_eq!(at(vec![("b", 1), ("a", 1)], vec![("a", 1), ("a", 2), ("b", 1)]).as_deref(), Some("a"));
    }

    #[test]
    fn a_tree_past_the_limit_is_different() {
        let nest = |d: usize| (0..d).fold(int(1), |v, _| n(WireType::Array, Val::Array(vec![v])));
        assert!(same_values(&nest(MAX_DEPTH), &nest(MAX_DEPTH)));
        assert!(!same_values(&nest(MAX_DEPTH + 1), &nest(MAX_DEPTH + 1)));
    }
}
