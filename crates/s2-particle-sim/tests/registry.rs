//! The committed list of classes matches the class files.

use std::collections::BTreeSet;
use std::path::Path;

#[path = "common/registry.rs"]
mod registry;

#[test]
fn the_registry_is_current() {
    let ops = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ops");
    let (text, classes) = registry::generate(&ops).unwrap();
    let committed = std::fs::read_to_string(ops.join("mod.rs")).unwrap().replace("\r\n", "\n");
    assert_eq!(committed, text, "run `cargo run -p s2-particle-sim --example gen-registry`");
    assert_eq!(classes, s2_particle_sim::REGISTRY.len());
}

#[test]
fn every_class_is_one_the_engine_has() {
    let mut names = BTreeSet::new();
    for c in s2_particle_sim::REGISTRY {
        let class = s2_particle::schema::schema().class(c.name).unwrap();
        assert_eq!(class.list, Some(c.list), "{}", c.name);
        assert!(names.insert(c.name) && !c.engine.is_empty(), "{}", c.name);
    }
}
