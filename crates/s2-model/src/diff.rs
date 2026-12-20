//! Which leaves differ between two documents: how an edit is shown to change only what it should.

use std::collections::BTreeMap;

use s2_kv3::{Document, Path};

/// Paths of scalar leaves whose wire type, flag or value differ, or that only one document has, in path order.
pub fn changed_leaves(a: &Document, b: &Document) -> Vec<Path> {
    let key = |p: &Path| p.to_string();
    let left: BTreeMap<String, (Path, String)> = a.leaves().map(|(p, n)| (key(&p), (p, format!("{:?}{:?}{:?}", n.ty, n.flag, n.value)))).collect();
    let mut right: BTreeMap<String, (Path, String)> = b.leaves().map(|(p, n)| (key(&p), (p, format!("{:?}{:?}{:?}", n.ty, n.flag, n.value)))).collect();
    let mut out: BTreeMap<String, Path> = BTreeMap::new();
    for (k, (p, v)) in left {
        match right.remove(&k) {
            Some((_, w)) if w == v => {}
            _ => {
                out.insert(k, p);
            }
        }
    }
    out.extend(right.into_iter().map(|(k, (p, _))| (k, p)));
    out.into_values().collect()
}
