//! Every particle snapshot of the installed game.
//!
//! cargo test -p s2-particle --release --test snapshot -- --ignored --nocapture

use std::collections::BTreeMap;

use s2_particle::snapshot::{attribute_number, Column, Data, Limits, Snapshot, BONE_INDICES, BONE_WEIGHTS};
use s2_testkit::{Corpus, Filter};

#[test]
#[ignore = "needs the game"]
fn every_snapshot() {
    let Some(corpus) = Corpus::open() else { return };
    let (mut files, mut with_strings, mut least, mut most) = (0, 0, usize::MAX, 0);
    let mut kinds: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut counts = Vec::new();
    let filter = Filter { extensions: vec!["vsnap_c".into()], ..Default::default() };
    corpus.for_each(&filter, |item| {
        let path = item.path;
        let snap = Snapshot::read(item.bytes).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(Snapshot::read_with(item.bytes, Limits::new(1 << 20)).is_ok(), "{path}: over 1 MiB");
        let n = snap.count();
        files += 1;
        with_strings += usize::from(!snap.strings().is_empty());
        (least, most) = (least.min(n), most.max(n));
        counts.push(n);
        let mut end = 0;
        for a in snap.attributes() {
            *kinds.entry((a.name.clone(), a.type_name.clone())).or_default() += 1;
            let len = match a.data.as_ref().unwrap_or_else(|| panic!("{path}: {} skipped", a.name)) {
                Data::Int(v) => v.len(),
                Data::Float(v) => v.len(),
                Data::Float3(v) => v.len(),
                Data::Skinning(v) => {
                    let strings = snap.strings().len();
                    assert!(v.iter().all(|s| s.bones.iter().all(|&b| b == u16::MAX || usize::from(b) < strings)), "{path}: bone past the strings");
                    assert!(v.iter().all(|s| s.weights.iter().all(|w| w.is_finite())), "{path}: weights");
                    v.len()
                }
                Data::String(v) => v.len(),
                other => panic!("{path}: {other:?}"),
            };
            assert_eq!(len, n, "{path}: {}", a.name);
            assert_eq!(a.data_offset, end, "{path}: {} is not packed", a.name);
            end += a.data_size;
            assert!(a.name == "skinning" || attribute_number(&a.name).is_some(), "{path}: {} is not a name the engine knows", a.name);
        }
        for (number, column) in snap.columns() {
            let (len, finite) = match column {
                Column::Float(v) => (v.len(), v.iter().all(|x| x.is_finite())),
                Column::Vector(v) => (v.len(), v.iter().flatten().all(|x| x.is_finite())),
                Column::Int(v) => (v.len(), true),
                Column::Bones(v) => (v.len(), true),
                other => panic!("{path}: {other:?}"),
            };
            assert!(len == n && finite, "{path}: column {number}");
        }
        assert!(snap.vector(0, n).is_some(), "{path}: no positions");
        assert_eq!(snap.bones(0).is_some(), snap.vector(BONE_WEIGHTS, 0).is_some());
        assert_eq!(snap.column(BONE_INDICES).is_some(), snap.attribute("skinning").or_else(|| snap.attribute("hitbox")).is_some(), "{path}");
    });
    counts.sort_unstable();
    println!("files {files}, with strings {with_strings}, particles {least}..{most}, median {}", counts.get(files / 2).unwrap_or(&0));
    for ((name, kind), by) in &kinds {
        println!("{name} {kind}: {by}");
    }
    assert!(files > 0);
}
