//! Small readers and builders over KV3 nodes.

use s2_kv3::{Node, NodeRef, Val, Value as Kv, Version, WireType};

use super::ValueError;

pub(crate) type Members = Vec<(String, Node)>;

pub(crate) fn node_ref(n: &Node) -> NodeRef<'_> {
    NodeRef { ty: n.ty, flag: n.flag, value: &n.value }
}

pub(crate) fn shape(what: &'static str, n: NodeRef<'_>) -> ValueError {
    ValueError::Shape { what, found: n.ty }
}

/// A number of any width; bools and strings are not numbers here.
pub(crate) fn number(n: NodeRef<'_>) -> Option<f64> {
    use WireType as T;
    match (n.ty, n.value) {
        (T::Int64Zero | T::UInt32Zero | T::DoubleZero, _) => Some(0.0),
        (T::Int64One | T::UInt32One | T::DoubleOne, _) => Some(1.0),
        (_, Val::Int(i)) => Some(*i as f64),
        (_, Val::UInt(u)) => Some(*u as f64),
        (_, Val::Float(f)) => Some(f64::from(*f)),
        (_, Val::Double(d)) => Some(*d),
        _ => None,
    }
}

/// A whole number stored as an integer.
pub(crate) fn integer(n: NodeRef<'_>) -> Option<i64> {
    use WireType as T;
    match (n.ty, n.value) {
        (T::Int64Zero | T::UInt32Zero, _) => Some(0),
        (T::Int64One | T::UInt32One, _) => Some(1),
        (_, Val::Int(i)) => Some(*i),
        (_, Val::UInt(u)) => i64::try_from(*u).ok(),
        _ => None,
    }
}

pub(crate) fn boolean(n: NodeRef<'_>) -> Option<bool> {
    n.as_bool()
}

pub(crate) fn text<'a>(n: NodeRef<'a>) -> Option<&'a str> {
    match n.value {
        Val::String(s) if n.ty == WireType::String => Some(s),
        _ => None,
    }
}

/// The items of an array, typed or not.
pub(crate) fn items<'a>(n: NodeRef<'a>) -> Option<Vec<NodeRef<'a>>> {
    matches!(n.value, Val::Array(_) | Val::Typed(_)).then(|| n.items().collect())
}

pub(crate) fn numbers(n: NodeRef<'_>) -> Option<Vec<f64>> {
    items(n)?.into_iter().map(number).collect()
}

pub(crate) fn is_table(n: NodeRef<'_>) -> bool {
    matches!(n.value, Val::Object(_))
}

pub(crate) fn member<'a>(n: NodeRef<'a>, key: &str) -> Option<NodeRef<'a>> {
    n.members().find(|(k, _)| *k == key).map(|(_, v)| v)
}

pub(crate) fn build(v: &Kv, version: Version) -> Result<Node, ValueError> {
    Node::from_value(v, version).map_err(|_| ValueError::TooDeep)
}

/// A node of a value in the form `current` has, when that form reads back as the value (`reads`); else a new node.
pub(crate) fn build_after(v: &Kv, current: Option<&Node>, version: Version, reads: impl Fn(NodeRef<'_>) -> bool) -> Result<Node, ValueError> {
    let kept = current.and_then(|c| Node::from_value_after(v, c, version).ok()).filter(|n| reads(node_ref(n)));
    kept.map_or_else(|| build(v, version), Ok)
}

/// Replaces the first member with this name, or appends it.
pub(crate) fn put(members: &mut Members, key: &str, node: Node) {
    match members.iter_mut().find(|(k, _)| k == key) {
        Some((_, n)) => *n = node,
        None => members.push((key.to_owned(), node)),
    }
}

/// How deep the containers of a node nest; a scalar is 0.
pub(crate) fn depth(n: &Node) -> usize {
    match &n.value {
        Val::Object(m) => 1 + m.iter().map(|(_, c)| depth(c)).max().unwrap_or(0),
        Val::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        Val::Typed(t) => 1 + t.items.iter().map(|v| depth(&Node::new(t.elem, v.clone()))).max().unwrap_or(0),
        _ => 0,
    }
}

/// `V_StringToFloat32`: the longest leading decimal number, 0 when there is none.
pub(crate) fn parse_float(s: &str) -> f64 {
    let t = s.trim_start().as_bytes();
    let len = t.iter().take(64).take_while(|c| c.is_ascii_digit() || b"+-.eE".contains(c)).count();
    (1..=len).rev().find_map(|i| std::str::from_utf8(t.get(..i)?).ok()?.parse::<f64>().ok().filter(|v| v.is_finite())).unwrap_or(0.0)
}

/// `V_StringToInt32`: an optional sign and decimal digits after leading spaces; `None` when there are no digits.
pub(crate) fn parse_int(s: &str) -> Option<i64> {
    let t = s.trim_start();
    let (sign, rest) = match t.as_bytes().first() {
        Some(b'-') => (-1, &t[1..]),
        Some(b'+') => (1, &t[1..]),
        _ => (1, t),
    };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    rest.get(..digits).filter(|d| !d.is_empty())?.parse::<i64>().ok().map(|v| sign * v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_parse_like_the_engine() {
        assert_eq!(parse_float(" 2.5x"), 2.5);
        assert_eq!(parse_float("abc"), 0.0);
        assert_eq!(parse_float("-1e2"), -100.0);
        assert_eq!(parse_int(" -12ab"), Some(-12));
        assert_eq!(parse_int("+3"), Some(3));
        assert_eq!(parse_int("x"), None);
        assert_eq!(parse_int("-"), None);
    }

    #[test]
    fn numbers_come_from_every_width() {
        let n = |ty, value| Node::new(ty, value);
        assert_eq!(number(node_ref(&n(WireType::DoubleOne, Val::None))), Some(1.0));
        assert_eq!(number(node_ref(&n(WireType::Float, Val::Float(0.5)))), Some(0.5));
        assert_eq!(integer(node_ref(&n(WireType::Double, Val::Double(2.0)))), None);
        assert_eq!(integer(node_ref(&n(WireType::UInt32Zero, Val::None))), Some(0));
        assert_eq!(number(node_ref(&n(WireType::True, Val::None))), None);
    }
}
