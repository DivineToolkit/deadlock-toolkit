//! The hitbox sets of every game model.
//!
//! cargo test -p s2-model --release --test hitboxes -- --ignored --nocapture

use std::collections::{BTreeMap, BTreeSet};

use s2_model::{HitboxShape, Model};
use s2_testkit::{Corpus, Filter, Report};

#[test]
#[ignore = "needs the game"]
fn every_model() {
    let Some(corpus) = Corpus::open() else { return };
    let mut report = Report::default();
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let mut set_names: BTreeMap<String, usize> = BTreeMap::new();
    let mut unresolved: BTreeMap<String, usize> = BTreeMap::new();
    let mut without_bone = BTreeSet::new();
    let filter = Filter { extensions: vec!["vmdl_c".into()], ..Default::default() };
    corpus.for_each(&filter, |item| {
        let mut add = |k: &str, by: usize| *n.entry(k.to_owned()).or_default() += by;
        let model = Model::parse(item.bytes).unwrap();
        add("models", 1);
        let sets = match model.hitbox_sets() {
            Ok(s) => s,
            Err(e) => return report.fail("vmdl_c", item.path, &e.to_string()),
        };
        // `Model::hitbox_sets` reads the first mesh only.
        assert!(model.meshes().all(|m| m.hitbox_sets().ok().as_ref() == Some(&sets)), "{}: the meshes differ", item.path);
        for b in model.meshes().flat_map(|m| m.hitbox_sets().unwrap_or_default()).flat_map(|s| s.hitboxes) {
            add(&format!("over every mesh, shape {:?}", b.shape), 1);
        }
        if sets.is_empty() {
            return report.pass("vmdl_c without sets");
        }
        add("models with sets", 1);
        add("sets", sets.len());
        let bones: BTreeSet<String> = model.skeleton().unwrap().into_iter().map(|b| b.name.to_ascii_lowercase()).collect();
        for set in &sets {
            *set_names.entry(set.name.clone()).or_default() += 1;
            add("hitboxes", set.hitboxes.len());
            add("sets keyed by another name", usize::from(set.key != set.name));
            for (i, b) in set.hitboxes.iter().enumerate() {
                assert!(b.min.iter().chain(&b.max).chain([&b.radius]).all(|v| v.is_finite()), "{}: {}", item.path, b.name);
                assert!(!matches!(b.shape, HitboxShape::Other(_)), "{}: shape of {}", item.path, b.name);
                add(&format!("shape {:?}", b.shape), 1);
                add("index is not the place in the set", usize::from(b.index as usize != i));
                add("translation only", usize::from(b.translation_only));
                if !bones.contains(&b.bone.to_ascii_lowercase()) {
                    add(&format!("unknown bone, shape {:?}", b.shape), 1);
                    *unresolved.entry(b.bone.clone()).or_default() += 1;
                    without_bone.insert(item.path.to_owned());
                }
            }
        }
        report.pass("vmdl_c with sets");
    });
    println!(
        "{n:#?}\nset names {set_names:?}\nunknown bones {unresolved:?} in {} models: {:?}",
        without_bone.len(),
        without_bone.iter().take(8).collect::<Vec<_>>()
    );
    report.print();
    report.assert_all_pass();
}
