//! Tests one class file before it is in the registry:
//! S2_SIM_CLASS=<absolute path> cargo test -p s2-particle-sim --features one-class --test one_class
//! Without `S2_SIM_CLASS` it is empty.
#![cfg(one_class)]

mod class {
    include!(env!("S2_SIM_CLASS"));
}

#[test]
fn the_class_is_one_the_engine_has() {
    let class = s2_particle::schema::schema().class(class::CLASS.name).unwrap();
    assert_eq!(class.list, Some(class::CLASS.list));
}
