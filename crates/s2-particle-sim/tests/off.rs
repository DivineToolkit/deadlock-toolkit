//! Functions turned off for a look at the rest.

mod common;

use common::*;
use s2_kv3::Path;
use s2_particle::List;
use s2_particle_sim::{without, Attribute, Effect, EffectLimits, SimError};

fn two_sizes() -> s2_particle::ParticleFile {
    let inits = vec![init(Attribute::RADIUS, uniform(1.0, 9.0)), init(Attribute::ALPHA, uniform(0.0, 1.0))];
    effect(vec![("m_Emitters", arr(vec![burst(3.0)])), ("m_Initializers", arr(inits))])
}

#[test]
fn a_function_turned_off_does_not_run() {
    let file = two_sizes();
    let paths: Vec<Path> = program(&file).report().functions.iter().map(|f| f.path.clone()).collect();
    assert_eq!(paths.iter().map(ToString::to_string).collect::<Vec<_>>(), ["m_Emitters[0]", "m_Initializers[0]", "m_Initializers[1]"]);

    let off = without(&file, &paths[1..2]).unwrap();
    let p = program(&off);
    assert_eq!(p.report().functions.iter().map(|f| f.disabled).collect::<Vec<_>>(), [false, true, false]);
    let mut one = sim(&off, 1);
    one.step(0.1);
    assert_eq!(one.count(), 3);
    assert!((0..3).all(|i| one.particles().float(Attribute::RADIUS, i) == p.definition().radius));

    let mut none = sim(&without(&file, &paths).unwrap(), 1);
    none.step(0.1);
    assert_eq!(none.count(), 0);
}

#[test]
fn the_file_given_stays_as_it_is() {
    let file = two_sizes();
    let all: Vec<Path> = program(&file).report().functions.iter().map(|f| f.path.clone()).collect();
    let _ = without(&file, &all).unwrap();
    assert!(program(&file).report().functions.iter().all(|f| !f.disabled));
    assert_eq!(without(&file, &[]).unwrap().system().functions(List::Initializers).len(), 2);
}

#[test]
fn only_paths_of_functions_are_taken() {
    let file = two_sizes();
    for path in ["m_Initializers", "m_Children[0]", "m_Initializers[0].m_InputValue"] {
        let path: Path = path.parse().unwrap();
        assert!(matches!(without(&file, std::slice::from_ref(&path)), Err(SimError::NotAFunction(p)) if p == path));
    }
    assert!(matches!(without(&file, &["m_Initializers[7]".parse().unwrap()]), Err(SimError::Value(_))));
}

#[test]
fn a_child_plays_without_it_too() {
    let child = two_sizes();
    let parent = effect(vec![("m_Children", arr(vec![obj(vec![("m_ChildRef", res("child"))])]))]);
    let load = |name: &str| match name {
        "parent" => Some(parent.clone()),
        "child" => without(&child, &["m_Emitters[0]".parse().unwrap()]).ok(),
        _ => None,
    };
    let effect = Effect::load("parent", load, EffectLimits::default()).unwrap();
    assert!(effect.systems()[1].program.report().functions[0].disabled);
}
